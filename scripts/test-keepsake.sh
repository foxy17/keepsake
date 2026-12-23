#!/usr/bin/env bash
# Tests scripts/keepsake and the installer against real containers:
#   scripts/test-keepsake.sh [IMAGE]
# Run it as an ordinary user. Needs Docker, free ports 80 and 443, curl and Python 3. IMAGE (default keepsake:ci) stands in for releases 9.9.1 and
# 9.9.2 and 9.9.4, and 9.9.3 is an image that never starts. Uses its own folder and ports 18470 and 18471.
set -euo pipefail
image=${1:-keepsake:ci}
repo=$(cd "$(dirname "$0")/.." && pwd)
name=ghcr.io/foxy17/keepsake
work=$(mktemp -d)
home=$work/keepsake-test
export KEEPSAKE_SYSTEM=no KEEPSAKE_DIR=$home KEEPSAKE_RELEASES=http://127.0.0.1:18080 KEEPSAKE_START_TIMEOUT=60
api=http://127.0.0.1:18470/admin/api

for v in 9.9.1 9.9.2 9.9.4; do docker tag "$image" $name:$v; done
printf 'FROM %s\nENTRYPOINT ["false"]\n' "$image" | docker build -q -t $name:9.9.3 - >/dev/null

# Some GitHub machines run a proxy of their own on 127.0.0.2:443, so nothing else can have port 443 on all addresses:
# https://github.com/actions/runner-images/issues/15496
# Here Caddy listens on 127.0.0.1 only (see release), and keepsake does not see that proxy.
mkdir "$work/web" "$work/bin"
printf '#!/bin/sh\n"%s" "$@" | grep -vF " 127.0.0.2:443 "\n' "$(command -v ss)" >"$work/bin/ss"
chmod +x "$work/bin/ss"
export PATH=$work/bin:$PATH
release() { # release VERSION: publishes the working tree as that version
  local dir=$work/web/download/v$1 files=$work/files
  rm -rf "$files" && mkdir -p "$dir" "$files/scripts"
  cp "$repo"/{docker-compose.yml,docker-compose.public.yml,Caddyfile,scripts/keepsake} "$files"
  cp "$repo/scripts/vps-doctor.py" "$files/scripts"
  sed -i -E 's/"(80:80|443:443)"/"127.0.0.1:\1"/' "$files/docker-compose.public.yml"
  echo "# $1" >>"$files/docker-compose.yml"
  echo "# $1" >>"$files/Caddyfile"
  echo "$1" >"$files/VERSION"
  tar -czf "$dir/keepsake-v$1-server.tar.gz" -C "$files" .
  (cd "$dir" && sha256sum ./*.gz | sed 's| \./| |' >SHA256SUMS.txt)
  echo "$1" >"$work/web/LATEST"
}
cat >"$work/serve.py" <<'PY'
import functools, http.server, pathlib, sys
root = pathlib.Path(sys.argv[1])
class Handler(http.server.SimpleHTTPRequestHandler):
    def do_HEAD(self):
        latest = self.path == "/latest"
        self.send_response(302 if latest else 200)
        if latest:
            self.send_header("Location", "/tag/v" + (root / "LATEST").read_text().strip())
        self.end_headers()
    def log_message(self, *args): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 18080), functools.partial(Handler, directory=root)).serve_forever()
PY
python3 "$work/serve.py" "$work/web" &
server=$!
cleanup() {
  local code=$?
  ((code == 0)) || (cd "$home" && docker compose logs --tail 30) || true
  kill $server || true
  docker rm -f keepsake-test-port >/dev/null 2>&1 || true
  (cd "$home" && docker compose down -v --remove-orphans >/dev/null 2>&1) || true
  docker run --rm -v "$work:/w" --user 0 --entrypoint sh "$image" -c 'rm -rf /w/*' || true
  rmdir "$work" || true
  docker image rm $name:9.9.{1,2,3,4,5} >/dev/null 2>&1 || true
  exit $code
}
trap cleanup EXIT

keepsake() { "$home/keepsake" "$@"; }
fail() { echo "FAILED: $*" >&2; exit 1; }
check() { local what=$1; shift; "$@" || fail "$what"; echo "ok  $what"; }
refuses() { local what=$1; shift; if "$@" >"$work/out" 2>&1; then cat "$work/out"; fail "$what"; fi; echo "ok  $what"; }
login() { [[ $(curl -s -o /dev/null -w '%{http_code}' -H 'Content-Type: application/json' -d "{\"password\":\"$1\"}" "$api/login") == 204 ]]; }
running() { [[ $(keepsake version) == "Keepsake $1" && $(docker inspect -f '{{.Config.Image}} {{.State.Health.Status}}' "$(cd "$home" && docker compose ps -q photofinder)") == "$name:$1 healthy" && ! -e $home/.keepsake/pending ]]; }
until_pending() { # until_pending PATTERN: waits for a step to begin
  local i
  for ((i = 0; i < 2400; i++)); do
    if grep -q "$1" "$home/.keepsake/pending" 2>/dev/null; then return; fi
    sleep 0.05
  done
  cat "$work/out"
  fail "never got to $1"
}
sleep 1

echo '== install'
release 9.9.1
sum=$work/web/download/v9.9.1/SHA256SUMS.txt
cp "$sum" "$work/sum" && sed -i 's/^......../00000000/' "$sum"
refuses 'a damaged download is not installed' sh "$repo/docs-site/landing/install.sh" --photos-on pc
[[ ! -e $home/keepsake ]] || fail 'left files behind'
cp "$work/sum" "$sum"
mkdir "$home" && echo '# mine' >"$home/docker-compose.yml"
refuses 'files of an installation made by hand are not replaced' sh "$repo/docs-site/landing/install.sh" --photos-on pc
[[ $(cat "$home/docker-compose.yml") == '# mine' ]] || fail 'replaced docker-compose.yml'
rm -r "$home"
refuses 'setup asks for what is missing' sh "$repo/docs-site/landing/install.sh" --photos-on pc --auto-update no </dev/null
printf 'KEEPSAKE_ADMIN_PORT=18470\nKEEPSAKE_GUEST_PORT=18471\n' >>"$home/.env"
check 'the same command continues' sh "$repo/docs-site/landing/install.sh" --domain none --auto-update no
check 'running' running 9.9.1
curl -fsS -H 'Content-Type: application/json' -d '{"password":"first-password"}' "$api/setup"
check 'setup can be repeated' keepsake setup --auto-update no
check 'and keeps the password' login first-password
check 'status' keepsake status
check 'doctor' keepsake doctor
cp "$home/.env" "$work/env" && chmod 0 "$home/.env"
refuses 'settings that cannot be read are not replaced' keepsake auto-update off
chmod 600 "$home/.env" && check 'they are as before' cmp "$home/.env" "$work/env"
if sudo -n true 2>/dev/null; then
  check 'with sudo' sudo "$home/keepsake" auto-update off
  check 'the settings stay mine' [ -O "$home/.env" ]
fi

echo '== update'
check 'nothing newer' keepsake update
echo '# mine' >>"$home/Caddyfile"
release 9.9.2
check 'update --check' keepsake update --check
check 'checking changes nothing' running 9.9.1
# Killed right after the switch begins, as in a power cut.
setsid "$home/keepsake" update >"$work/out" 2>&1 &
updater=$!
until_pending '^swap'
kill -9 -- -$updater
wait $updater 2>/dev/null || true
grep -q '^swap' "$home/.keepsake/pending" || { cat "$work/out"; fail 'the update was not interrupted'; }
check 'an interrupted update is finished' keepsake start
check 'running the new version' running 9.9.2
check 'password kept' login first-password
check 'an edited file is kept' grep -q '^# mine' "$home/Caddyfile"
check 'with the new one beside it' grep -q '^# 9.9.2' "$home/Caddyfile.new"
check 'other files are new' grep -q '^# 9.9.2' "$home/docker-compose.yml"
release 9.9.3
truncate -s 3000 "$work"/web/download/v9.9.3/*.gz
(cd "$work/web/download/v9.9.3" && sha256sum ./*.gz | sed 's| \./| |' >SHA256SUMS.txt)
refuses 'a cut-off archive is refused' keepsake update
check 'without touching the gallery' running 9.9.2
release 9.9.3
refuses 'a version that does not start is undone' keepsake update
check 'because it did not start' grep -q '9.9.3 did not start. Going back to 9.9.2' "$work/out"
check 'the old version runs again' running 9.9.2
check 'with its files' grep -q '^# 9.9.2' "$home/docker-compose.yml"
check 'and its data' login first-password
check 'the nightly update skips it' keepsake update --auto
check 'still running' running 9.9.2

# As in a power cut while the new files are written.
rm "$home/.keepsake/skip"
setsid "$home/keepsake" update >"$work/out" 2>&1 &
updater=$!
until_pending '^swap'
kill -9 -- -$updater
wait $updater 2>/dev/null || true
truncate -s 400 "$home/docker-compose.yml"
refuses 'an update with half a Compose file is undone' keepsake _recover
check 'the old version runs' running 9.9.2
rm "$home/.keepsake/skip"
# Ctrl+C while the gallery is off. Python, because background jobs of a script ignore Ctrl+C.
python3 -c 'import os, signal, sys; signal.signal(signal.SIGINT, signal.SIG_DFL); os.setsid(); os.execv(sys.argv[1], sys.argv[1:])' \
  "$home/keepsake" update >"$work/out" 2>&1 &
updater=$!
until_pending '^paused'
kill -INT -- -$updater
if wait $updater; then fail 'Ctrl+C did not stop the update'; fi
check 'Ctrl+C brings the gallery back' running 9.9.2
rm -f "$home/.keepsake/skip"
# As in a power cut after the old version is back. Guests go on using it.
setsid "$home/keepsake" update >"$work/out" 2>&1 &
updater=$!
until_pending '^rollback'
until_pending '^paused'
kill -9 -- -$updater
wait $updater 2>/dev/null || true
(cd "$home" && docker compose up -d --wait) 2>/dev/null
printf 'newer-password' | keepsake password
check 'an interrupted undo is finished' keepsake _recover
check 'without going back in time again' login newer-password
check 'the replaced database is kept' docker run --rm --user 0 -v "$home/data:/data" --entrypoint sh "$image" -c 'ls /data/undone-*/photofinder.db >/dev/null'
printf 'first-password' | keepsake password
docker run -d --name keepsake-test-port -p 127.0.0.1:443:443 --entrypoint sleep "$image" 600 >/dev/null
refuses 'a port that another program uses is not taken' env KEEPSAKE_YES=true "$home/keepsake" domain one.localhost
check 'and it says which' grep -q 'Another program uses port 443' "$work/out"
docker rm -f keepsake-test-port >/dev/null
# A public address. Caddy signs .localhost names itself.
KEEPSAKE_YES=true keepsake domain one.localhost >"$work/out" 2>&1 || cat "$work/out"
caddy() { docker inspect -f "$1" "$(cd "$home" && docker compose ps -q caddy)"; }
serves() { [[ $(curl -sk --resolve "$1:443:127.0.0.1" -o /dev/null -w '%{http_code}' "https://$1/admin/api/state") == 401 ]]; }
serves one.localhost || cat "$work/out"
check 'the public address' serves one.localhost
cat >"$work/later.py" <<'PY'
import os, pty, sys
pid, terminal = pty.fork()
if pid == 0:
    os.execv(sys.argv[1], sys.argv[1:])
seen = b""
while True:
    try: data = os.read(terminal, 1024)
    except OSError: break
    if not data: break
    if b"finish later" not in seen and b"finish later" in seen + data: os.write(terminal, b"q\n")
    seen += data
sys.exit(b"finish later" not in seen)
PY
check 'another address can wait' python3 "$work/later.py" "$home/keepsake" domain two.localhost
check 'restart' keepsake restart
check 'and the working one stays' serves one.localhost
cp "$home/.keepsake/releases/9.9.2/Caddyfile" "$home/Caddyfile"
caddy_started=$(caddy '{{.State.StartedAt}}')
release 9.9.4
echo 'services: {helper: {image: "'$name:9.9.3'"}}' >"$home/compose.override.yaml"
# The connection drops: the terminal hangs up and nobody reads the output any more.
setsid bash -c "'$home/keepsake' update 2>&1 | cat >/dev/null" &
updater=$!
until_pending '^paused'
kill -HUP -- -$updater
wait $updater 2>/dev/null || true
for ((i = 0; i < 1200; i++)); do [[ -e $home/.keepsake/pending ]] || break; sleep 0.1; done
check 'an update goes on without its terminal, whatever other services do' running 9.9.4
rm "$home/compose.override.yaml"
check 'and nothing is undone' login first-password
check 'Caddy reads its new file' [ "$(caddy '{{.State.StartedAt}}')" != "$caddy_started" ]
check 'no public address' keepsake domain none

echo paused >"$home/.keepsake/pending"
check 'a new outer password' keepsake password outer >"$work/out" 2>&1
password=$(sed -n 's/^ *Password  *//p' "$work/out")
check 'is shown' [ ${#password} = 20 ]
check 'and stored nowhere' [ -z "$(grep -rlF "$password" "$home/.env" "$home"/.keepsake/*.log)" ]

echo '== backup and restore'
check 'backup' keepsake backup --photos
backup=$(echo "$home"/backups/*.tar)
check 'running after the backup' running 9.9.4
printf 'second-password\n' | keepsake password
check 'password change' login second-password
refuses 'the old password is gone' login first-password
refuses 'restore asks first' keepsake restore "$backup" </dev/null
echo no >"$work/not-a-backup.tar"
refuses 'other files are refused' keepsake restore "$work/not-a-backup.tar"
check 'restore' env KEEPSAKE_YES=true "$home/keepsake" restore "$backup"
check 'the old password is back' login first-password

echo '== receive a library from a PC'
id=0123456789abcdef library=$work/library
mkdir -p "$library/photos/1" "$library/data/cache/1"
tar -xOf "$backup" data/photofinder.db >"$library/data/photofinder.db"
echo photo >"$library/photos/1/Zoë's photo.jpg"
echo preview >"$library/data/cache/1/preview.jpg"
put() { tar -cf - -C "$1" data photos | keepsake receive put "$2"; }
check 'empty at first' grep -qxE 'keepsake-receive 1 [0-9]+' <(keepsake receive list $id)
tar -cf - -C "$library" photos | keepsake receive put $id
check 'lists what arrived' grep -qP "^6\tphotos/1/Zoë's photo.jpg$" <(keepsake receive list $id)
refuses 'half a library is refused' keepsake receive finish $id
put "$library" $id
# The connection drops while the new library starts: kept, not undone.
setsid "$home/keepsake" receive finish $id >"$work/out" 2>&1 &
finisher=$!
until_pending '^library'
sleep 1
kill -9 -- -$finisher
wait $finisher 2>/dev/null || true
grep -q '^library' "$home/.keepsake/pending" || { cat "$work/out"; fail 'finish was not interrupted'; }
check 'an interrupted finish is completed' keepsake _recover
check 'running with it' running 9.9.4
check 'the app can read the photos' docker exec "$(cd "$home" && docker compose ps -q photofinder)" cat "/photos/1/Zoë's photo.jpg"
refuses 'sending the same one again' keepsake receive list $id
check 'says it is already there' grep -q 'already running' "$work/out"
refuses 'also when replacing' keepsake receive list $id --replace
refuses 'a second library needs --replace' keepsake receive list abcdef0123456789
refuses 'odd names are refused' keepsake receive list ../../etc
echo broken >"$library/data/photofinder.db"
put "$library" abcdef0123456789
echo 'services: {photofinder: {labels: {mine: "yes"}}}' >"$home/docker-compose.override.yml"
refuses 'a library that does not open is undone' keepsake receive finish abcdef0123456789 --replace
check 'because it did not open' grep -q 'did not start' "$work/out"
check 'the previous one runs again' running 9.9.4
check 'with its password' login first-password
check 'and sending can continue' put "$library" abcdef0123456789
check 'my override file is used' [ "$(docker inspect -f '{{.Config.Labels.mine}}' "$(cd "$home" && docker compose ps -q photofinder)")" = yes ]
check 'cleanup' env KEEPSAKE_YES=true "$home/keepsake" cleanup
[[ -z $(find "$home" -maxdepth 2 -name '*.before-*' -o -name '*.undone-*' -o -path '*/incoming/*') ]] || fail 'cleanup left something'

echo '== a data folder elsewhere, reached through a link'
keepsake stop
check 'the nightly update leaves a stopped gallery alone' keepsake update --auto
mkdir "$work/disk"
docker run --rm --user 0 -v "$work:/w" --entrypoint mv "$image" /w/keepsake-test/data /w/disk/data
ln -s "$work/disk/data" "$home/data"
rm -f "$home/.keepsake/skip"
check 'start' keepsake start
release 9.9.5
docker tag $name:9.9.3 $name:9.9.5
refuses 'a broken update is undone here too' keepsake update
check 'the old version runs' running 9.9.4
check 'with its data' login first-password
if sudo -n true 2>/dev/null; then
  sudo mount -t tmpfs none "$home/photos"
  refuses 'a disk is not replaced as a whole' keepsake receive list 1111111111111111 --replace
  sudo umount "$home/photos"
  check 'and it says why' grep -q 'a disk of its own' "$work/out"
fi

echo '== a data folder that only Compose can find'
rm "$home/data"
long="Zoë & Sam's photos of our whole family and all of our friends, with a name that is far too long"
docker run --rm --user 0 -v "$work:/w" --entrypoint mv "$image" /w/disk/data "/w/disk/$long"
printf 'KEEPSAKE_DATA_DIR="~/%s"\n' "$long" >>"$home/.env"
export HOME=$work/disk
check 'start' keepsake start
check 'the same data' login first-password
check 'backup' keepsake backup "$work/other"
check 'has the database' tar -xOf "$(echo "$work"/other/*.tar)" data/photofinder.db >/dev/null
echo 'All passed'
