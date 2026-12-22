#!/bin/sh
# Build a tagged release's two images and push them to the registry (ADR-025 decision 17).
#
#   scripts/publish-images.sh <version>        # 0.1.0, with HEAD at the tag v0.1.0
#
# There is no CI, so this runs on the development PC. DOCKER selects the docker command
# (DOCKER="wsl.exe -e docker" on Windows), and that docker must already be signed in to the
# registry with write:packages. This script handles no credential except the token `gh` already
# holds, used to ask ghcr.io which tags exist.
#
# A published tag is never overwritten. Running it again after a failed push is safe: an image
# already there is accepted only when it was built from this same commit.
set -eu

version="${1:?usage: publish-images.sh <version>}"
docker_cmd="${DOCKER:-docker}"
registry="${CENSUS_IMAGE_REPO:-ghcr.io/horryworks}"
cd "$(dirname "$0")/.."

# Git Bash would otherwise rewrite /etc/... arguments into Windows paths on their way to docker.
dkr() { MSYS_NO_PATHCONV=1 $docker_cmd "$@"; }
die() { echo "publish-images: $*" >&2; exit 1; }

echo "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' \
  || die "'$version' is not a version (0.1.0, without the v)"
tag="v$version"
[ -z "$(git status --porcelain)" ] || die "the working tree is not clean"
[ "$(git rev-parse -q --verify "refs/tags/$tag^{commit}")" = "$(git rev-parse HEAD)" ] \
  || die "HEAD is not at the tag $tag"
grep -q "^version = \"$version\"$" Cargo.toml || die "Cargo.toml does not say $version"
ref="$(git rev-parse --short HEAD)"

# Prints 200 (published) or 404 (not). Anything else means we do not know, and stops the run.
tag_status() {
  host="${registry%%/*}"
  path="${registry#"$host"}"
  path="${path#/}"
  repo="${path:+$path/}$1"
  if [ "$host" = ghcr.io ]; then
    token="$(printf 'user = "x:%s"\n' "$(gh auth token)" \
      | curl -fsS -K - "https://ghcr.io/token?service=ghcr.io&scope=repository:$repo:pull" \
      | sed 's/.*"token":"\([^"]*\)".*/\1/')"
    printf 'header = "Authorization: Bearer %s"\n' "$token" | curl -sS -K - -o /dev/null \
      -w '%{http_code}' -H 'Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json' \
      "https://ghcr.io/v2/$repo/manifests/$tag"
  else
    # A local test registry.
    curl -sS -o /dev/null -w '%{http_code}' \
      -H 'Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.v2+json, application/vnd.oci.image.manifest.v1+json' \
      "http://$host/v2/$repo/manifests/$tag"
  fi
}

# An image must say it is this commit and a release build.
check_image() {
  got="$(dkr run --rm --entrypoint cat "$1" /etc/census-source-ref /etc/census-build-profile | tr '\n' ' ')"
  [ "$got" = "$ref release " ] || die "$1 says '$got', expected '$ref release'"
}

core_status="$(tag_status census-core)"
web_status="$(tag_status census-web)"
for s in "$core_status" "$web_status"; do
  case "$s" in 200 | 404) ;; *) die "the registry answered $s; cannot tell whether $tag exists" ;; esac
done

for name in census-core census-web; do
  image="$registry/$name:$tag"
  if [ "$name" = census-core ]; then status="$core_status"; context=.; else status="$web_status"; context=web; fi
  if [ "$status" = 200 ]; then
    dkr pull -q "$image" >/dev/null
  else
    echo "publish-images: building $image from $ref"
    dkr build --pull -f "docker/$name.Dockerfile" -t "$image" \
      --build-arg "SOURCE_REF=$ref" --build-arg BUILD_PROFILE=release "$context"
  fi
  check_image "$image"
done

core="$registry/census-core:$tag"
dkr run --rm "$core" migrations | grep -q "\"core_version\":\"$version\"" \
  || die "$core does not report version $version"
dkr run --rm --entrypoint cat "$core" /usr/share/census/docker-compose.deploy.yml \
  | cmp -s - docker-compose.deploy.yml || die "$core carries a different docker-compose.deploy.yml"

# Both images are good before either is pushed.
if [ "$core_status" = 404 ]; then dkr push "$core"; fi
if [ "$web_status" = 404 ]; then dkr push "$registry/census-web:$tag"; fi

[ "$(tag_status census-core) $(tag_status census-web)" = "200 200" ] \
  || die "pushed, but the registry does not list $tag for both images"
echo "publish-images: $tag is published ($ref) in $registry"
