#!/usr/bin/env python3
"""Read-only checks for a Keepsake Compose deployment. Run in the Compose directory."""
import argparse
import http.client
import json
import platform
import socket
import subprocess
import sys


def docker(*args):
    return subprocess.run(["docker", *args], capture_output=True, text=True,
                          timeout=20, check=True).stdout.strip()


def check_http(host, port, path, expected, tls=False):
    client = http.client.HTTPSConnection if tls else http.client.HTTPConnection
    conn = client(host, port, timeout=6)
    try:
        conn.request("GET", path)
        response = conn.getresponse()
        if response.status not in expected:
            raise ValueError(f"HTTP {response.status}, expected {expected}")
        return f"HTTP {response.status}"
    finally:
        conn.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--guest", metavar="HOST", help="Guest domain, without https://")
    parser.add_argument("--event", metavar="SLUG", help="Check a real event through the guest domain")
    parser.add_argument("--admin", metavar="HOST", help="Caddy dashboard domain")
    parser.add_argument("--egress", action="store_true", help="Check outbound HTTPS from the host")
    parser.add_argument("--external", action="store_true", help="Only check domains, from another network")
    args = parser.parse_args()
    if args.external and not (args.guest or args.admin):
        parser.error("--external requires --guest or --admin")
    if args.event and (not args.guest or not args.event.replace("-", "").isalnum()):
        parser.error("--event requires --guest and an event slug")
    failures = []

    def check(name, probe, hint):
        try:
            result = probe()
            print(f"OK    {name}  {result}")
            return result
        except (OSError, subprocess.SubprocessError, ValueError, http.client.HTTPException) as exc:
            failures.append(name)
            print(f"FAIL  {name}  {exc}\n      {hint}")

    if not args.external:
        print("Host", platform.system(), platform.machine())
        cid = check("Compose service", lambda: docker("compose", "ps", "-aq", "photofinder"),
                    "Check Docker permissions, Compose installation and current directory.")
        if cid == "":
            failures.append("service")
            print("FAIL  Service not created. Check docker compose config -q and docker compose up -d.")
        if cid:
            info = json.loads(docker("inspect", cid))[0]
            state = info["State"]
            print("Container", state["Status"], "restarts", info["RestartCount"],
                  "health", state.get("Health", {}).get("Status", "none"))
            if state.get("Health", {}).get("Status") != "healthy":
                failures.append("health")
                print("FAIL  Wait for startup or check docker compose logs --tail 50 photofinder.")
            if state["OOMKilled"] or not state["Running"]:
                failures.append("runtime")
                print("FAIL  Exit", state["ExitCode"], "OOM killed", state["OOMKilled"],
                      "Check docker compose logs --tail 50 photofinder and available RAM.")
            else:
                check("Data and photos", lambda: docker("exec", cid, "sh", "-ec",
                      "test -w /data && test -r /photos && test -x /photos && df -h /data /photos"),
                      "Check bind mounts and UID 1000 permissions. Keep /photos read-only.")
                check("Memory", lambda: docker("stats", "--no-stream", "--format", "{{.MemUsage}}", cid),
                      "Check docker stats and host memory limits.")
                for port, expected in [(8470, 200), (8471, 404)]:
                    mappings = info["NetworkSettings"]["Ports"].get(f"{port}/tcp") or []
                    if not mappings or any(m["HostIp"] != "127.0.0.1" for m in mappings):
                        failures.append(str(port))
                        print(f"FAIL  {port} should be published only on 127.0.0.1.")
                        continue
                    check(f"Listener {port}", lambda: check_http("127.0.0.1", int(mappings[0]["HostPort"]),
                          "/admin/api/state", [expected]),
                          "Check port mappings, startup logs and whether guest admin exposure is enabled.")
    if args.egress:
        for host in ("ghcr.io", "huggingface.co", "github.com"):
            check(host, lambda: check_http(host, 443, "/v2/" if host == "ghcr.io" else "/",
                  [200, 301, 302, 307, 308, 401], True), "Check DNS, outbound TCP 443, routes, clock and CA trust.")
    for host, status in [(args.guest, 404), (args.admin, 401)]:
        if not host:
            continue
        if check(f"DNS {host}", lambda: sorted({r[4][0] for r in socket.getaddrinfo(host, 443)}),
                 "Check A/AAAA records and resolver settings."):
            check(f"HTTPS {host}", lambda: check_http(host, 443, "/admin/api/state", [status], True),
                  "Check public IP, cloud ingress, host firewall, certificate and reverse proxy routing.")
    if args.event:
        check("Guest event", lambda: check_http(args.guest, 443, f"/e/{args.event}/api/event", [200], True),
              "Check the event slug, guest port and Caddy upstream.")
    return int(bool(failures))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, subprocess.SubprocessError, ValueError) as exc:
        sys.exit(f"Inspection failed: {exc}. Check Docker and retry.")
