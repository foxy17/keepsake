#!/usr/bin/env bash
set -euo pipefail
image=${1:-keepsake:ci}
test "$(docker image inspect "$image" --format '{{.Architecture}}')" = "$2"
id=$(docker run -d --network none --cpus 1 --memory 256m --memory-swap 256m \
  -e PHOTOFINDER_GALLERY_ONLY=true "$image")
trap 'docker logs "$id"; docker rm -fv "$id" >/dev/null' EXIT
for _ in {1..40}; do
  status=$(docker inspect -f '{{.State.Health.Status}}' "$id")
  if [[ $status == healthy ]]; then break; fi
  sleep 1
done
test "$status" = healthy
docker exec "$id" bash -ec '
  test ! -e /data/models || test -z "$(ls -A /data/models)"
  for port in 8470 8471; do
    exec 3<>/dev/tcp/127.0.0.1/$port
    printf "GET /admin/api/state HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n" >&3
    read -r -t 4 status <&3
    if [[ $port == 8470 ]]; then [[ $status == *" 200 "* ]]; else [[ $status == *" 404 "* ]]; fi
  done'
docker stats --no-stream --format '{{.MemUsage}}' "$id"
