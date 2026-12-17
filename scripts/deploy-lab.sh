#!/bin/sh
# Ship the current checkout to the Proxmox verification VM (ADR-007) and (re)start the stack.
#
#   scripts/deploy-lab.sh <ssh-target>
#
# <ssh-target> is anything `ssh` accepts (a Host alias from ~/.ssh/config, or user@address);
# the real address is deliberately not written in this repository.
#
# The images are built here and sent over SSH (`docker save | docker load`), so the VM needs
# only Docker. DOCKER selects the docker command: on the Windows development PC, whose Docker
# lives in WSL, run it as  DOCKER="wsl.exe -e docker" scripts/deploy-lab.sh <ssh-target>
set -eu

target="${1:?usage: deploy-lab.sh <ssh-target>}"
docker_cmd="${DOCKER:-docker}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
remote_dir="census"

ref="$(git -C "$repo" rev-parse --short HEAD)"
if [ -n "$(git -C "$repo" status --porcelain)" ]; then
  ref="${ref}-dirty"
fi
echo "deploy-lab: building images for ${ref}"

# Build through compose so the images get the same tags and SOURCE_REF as a local `up --build`.
# Run from the repository root: WSL's docker maps the Windows working directory through /mnt.
# WSLENV is what carries SOURCE_REF across `wsl.exe` (Windows does not pass the environment into
# WSL otherwise, and the image would record "dev"); it is ignored everywhere else.
export SOURCE_REF="$ref"
export WSLENV="${WSLENV:+${WSLENV}:}SOURCE_REF"
(cd "$repo" && $docker_cmd compose build)

echo "deploy-lab: sending images to ${target}"
$docker_cmd save census-core:dev census-web:dev | gzip -1 \
  | ssh "$target" 'gunzip | docker load'

echo "deploy-lab: sending the composition"
ssh "$target" "mkdir -p ${remote_dir}"
scp -q "$repo/docker-compose.yml" "$repo/docker-compose.lab.yml" "${target}:${remote_dir}/"

echo "deploy-lab: starting the stack"
ssh "$target" "cd ${remote_dir} && docker compose -f docker-compose.yml -f docker-compose.lab.yml up -d --no-build --remove-orphans && docker compose -f docker-compose.yml -f docker-compose.lab.yml ps --format '{{.Service}} {{.Status}} {{.Ports}}'"
echo "deploy-lab: done (${ref})"
