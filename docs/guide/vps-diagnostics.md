# VPS network checks

[All guides](../index.md) · [Deployment guide](docker-and-vps.md) · [Guest links](sharing-links.md)

With the `keepsake` command, start with `keepsake doctor`.

Work from the container outwards. A healthy container proves the dashboard answered
inside Docker. It says nothing about the public IP, DNS or TLS.

## Check from the dashboard

Open the event and choose **Sharing → Gallery and upload diagnostics → Run checks**. The dashboard shows the paths Keepsake uses. With the supplied Compose file, it also shows the configured host folders. Expand **Check Docker mounts on the host** to verify them.

- If DNS fails but the guest port answers, check the domain and DNS records. If the guest port fails, check the listener and the port your proxy uses.
- If the photo folder is readable but originals fail, compare filenames and check that the correct folder is mounted. The check opens up to the first 50 indexed files.
- The photo mount can stay read-only. The data folder needs write access. Uploads pause below 2 GiB of free space.

Use **Copy report without paths** to share the results. It leaves out addresses, paths and credentials. Try the guest link from another network even if all local checks pass.

## Check the host and container

Run these commands in the Compose directory. Check logs for private details before sharing them.

```sh
docker compose config -q
docker compose ps
python3 scripts/vps-doctor.py
docker compose logs --tail 50 photofinder
```

| Symptom | Check | Next step |
|---|---|---|
| Docker cannot connect | `docker info` | Check daemon status and user permissions. A Docker socket grants host control. |
| No matching image or exec format error | `uname -m`, `docker buildx imagetools inspect ghcr.io/foxy17/keepsake:0.4.8` | Use a 64-bit Linux host. Remove a forced platform and pull the native image. |
| Restart loop, exit 137 | `docker stats --no-stream`, `free -h`, `docker inspect -f '{{.State.OOMKilled}}' "$(docker compose ps -aq photofinder)"` | If the kernel killed the process, try gallery-only mode and check container limits. Exit 137 alone does not prove an OOM kill. |
| Cannot open database | `ls -ldn data photos`, `df -h`, `df -i` | Check free space, inodes and UID 1000 access. A read-only SQLite directory cannot store its journal. Check SELinux audit logs on enforcing hosts. |
| Health check fails | `docker compose logs --tail 50 photofinder` | Check mount paths and port conflicts. Use `ss -lnt` to see occupied ports. |
| Login shows first-run setup unexpectedly | Inspect the data mount and version | Stop before setting another password. Restore the correct data folder. A fresh PC export intentionally requires new admin setup. |
| Empty event or missing originals | `docker compose exec photofinder ls -ld /photos /data/cache` | Check case-sensitive file names, directory traversal permissions and the event path. Exported events use numeric subdirectories. |
| Index or selfie unavailable | Check the dashboard mode | Gallery-only disables processing. Full mode requires working model downloads and enough memory. |
| Upload rejected | Check free space, upload settings, deadlines and proxy body limits | Guest uploads stop below 2 GB free on the data disk. |

For default ports, `curl -i http://127.0.0.1:8470/admin/api/state` should return 200.
The same request on 8471 should return 404. A 200 on 8471 means the dashboard is exposed
on the guest listener. Turn off **Allow opening this dashboard through the public link**.

## Public HTTPS

Run the doctor on the server, then repeat the second command on a computer outside that
network with Python 3 and a copy of the script. Replace `weekend` with the slug in your event link.

```sh
python3 scripts/vps-doctor.py --egress
python3 scripts/vps-doctor.py \
  --external --domain photos.example.org --event weekend
```

On the same domain, the guest event must return 200 and `/admin/api/state` must return 401
before the outer login. The container guest listener still returns 404 for the dashboard. These status
checks assume the supplied Caddy configuration. A different proxy may use a different challenge.

1. **DNS**. Check both A and AAAA records against the assigned addresses. Remove stale IPv6
   records if IPv6 is unavailable. An ephemeral public IP can change after a VM stops.
2. **Routing**. A public IPv4 service needs a public IP and a route to an internet gateway.
   Outbound NAT alone cannot receive incoming web connections.
3. **Cloud firewall**. For [AWS](https://docs.aws.amazon.com/vpc/latest/userguide/vpc-security-groups.html),
   check the security groups on the actual network interface and the subnet network ACL in both
   directions. For [Oracle Cloud](https://docs.oracle.com/en-us/iaas/Content/Network/Concepts/securityrules.htm),
   check the subnet security lists and any network security groups on the VNIC. Include return
   traffic for stateless rules. Permit TCP 80 and 443 for the intended web audience. Restrict
   SSH to trusted sources. Keep 8470 and 8471 private.
4. **Host firewall**. Inspect the active rules with `sudo nft list ruleset`, `sudo ufw status verbose`
   or `sudo firewall-cmd --list-all` as applicable. Check [Docker packet filtering](https://docs.docker.com/engine/network/packet-filtering-firewalls/).
   Published ports can bypass UFW rules. Keep the SSH session open while changing rules and
   verify a second login. Do not flush firewall rules.
5. **TLS and proxy**. Check `docker compose logs --tail 50 caddy`. For
   [automatic HTTPS](https://caddyserver.com/docs/automatic-https), point DNS at the server
   before starting Caddy. Check the system clock, certificate authority connectivity and
   port conflicts. A 502 usually points to the upstream container. An unexpected 401 on the
   guest album suggests the proxy is asking guests for the dashboard login.
6. **Outbound access**. The optional egress check tests host DNS and HTTPS to the registry,
   model host and connector download host. A registry 401 is a reachable authentication challenge.
   Container DNS, redirected downloads and provider quotas can still fail. Check the relevant
   container logs. A Cloudflare Tunnel also needs its [outbound connections](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/tunnel-with-firewall/).

For an offline host, transfer a matching architecture image with `docker save` and `docker load`,
then run `docker compose up -d --pull never --no-build --wait` in gallery-only mode.
This serves a local network. Public links and certificate issuance still need connectivity.
