#!/bin/sh
# Ship the current checkout to the Proxmox verification VM (ADR-007) and (re)start the stack.
#
#   scripts/deploy-lab.sh <ssh-target>
#
# <ssh-target> is anything `ssh` accepts (a Host alias from ~/.ssh/config, or user@address);
# the real address is deliberately not written in this repository.
#
# The VM runs the same composition as any deployment (docker-compose.deploy.yml, ADR-025). Only
# the images differ: they are built here, tagged with the commit and sent over SSH
# (`docker save | docker load`), never pushed to a registry. The VM's `.env` holds its own
# settings and must exist already; this script changes one line of it, CENSUS_IMAGE_TAG.
#
# DOCKER selects the docker command: on the Windows development PC, whose Docker lives in WSL,
# run it as  DOCKER="wsl.exe -e docker" scripts/deploy-lab.sh <ssh-target>
set -eu

target="${1:?usage: deploy-lab.sh <ssh-target>}"
docker_cmd="${DOCKER:-docker}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
remote_dir="census"
registry="ghcr.io/horryworks"

ref="$(git -C "$repo" rev-parse --short HEAD)"
if [ -n "$(git -C "$repo" status --porcelain)" ]; then
  ref="${ref}-dirty"
fi

ssh "$target" "test -f ${remote_dir}/.env" || {
  echo "deploy-lab: no ${remote_dir}/.env on ${target}; make one from census.env.example first" >&2
  exit 1
}
echo "deploy-lab: building images for ${ref}"

# Build through compose so the images are the ones a local `up --build` makes.
# Run from the repository root: WSL's docker maps the Windows working directory through /mnt.
# WSLENV is what carries SOURCE_REF across `wsl.exe` (Windows does not pass the environment into
# WSL otherwise, and the image would record "dev"); it is ignored everywhere else.
export SOURCE_REF="$ref"
export WSLENV="${WSLENV:+${WSLENV}:}SOURCE_REF"
(cd "$repo" && $docker_cmd compose build)
for name in census-core census-web; do
  $docker_cmd tag "${name}:dev" "${registry}/${name}:${ref}"
done

echo "deploy-lab: sending images to ${target}"
$docker_cmd save "${registry}/census-core:${ref}" "${registry}/census-web:${ref}" | gzip -1 \
  | ssh "$target" 'gunzip | docker load'

echo "deploy-lab: sending the composition"
scp -q "$repo/docker-compose.deploy.yml" "${target}:${remote_dir}/docker-compose.deploy.yml.new"

echo "deploy-lab: starting the stack"
# The new composition is checked against the VM's `.env` before it replaces the running one.
ssh "$target" "sh -s -- '${remote_dir}' '${ref}'" <<'REMOTE'
set -eu
cd "$1"
CENSUS_IMAGE_TAG="$2" docker compose -f docker-compose.deploy.yml.new config -q
mv docker-compose.deploy.yml.new docker-compose.deploy.yml
echo "deploy-lab: was $(grep '^CENSUS_IMAGE_TAG=' .env || echo 'not set')"
if grep -q '^CENSUS_IMAGE_TAG=' .env; then
  sed -i "s/^CENSUS_IMAGE_TAG=.*/CENSUS_IMAGE_TAG=$2/" .env
else
  echo "CENSUS_IMAGE_TAG=$2" >>.env
fi
set -- -f docker-compose.deploy.yml
if [ -f docker-compose.local.yml ]; then set -- "$@" -f docker-compose.local.yml; fi
docker compose "$@" up -d --no-build --remove-orphans </dev/null
docker compose "$@" ps --format '{{.Service}} {{.Status}} {{.Ports}}' </dev/null
REMOTE
echo "deploy-lab: done (${ref})"
