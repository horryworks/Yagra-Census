#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Moving this deployment to another release (ADR-025). It runs as root with the Docker socket.
#
#   census-upgrade.sh plan  <run-id> <tag>
#   census-upgrade.sh apply <run-id> <tag> <plan-id> <postgres-ok: 0|1> <return-ok: 0|1>
#
# `census-updater` reads this file out of the image of the core that is running and starts it in a
# throwaway container of its own, outside the composition: `docker compose up` may then replace the
# updater, core and web without stopping the work. The arguments are checked before they get here.
#
# `plan` only fetches and looks. `apply` does what a plan found, and nothing is touched until the
# backup exists. Going back is an `apply` of an older tag.
#
# When the new core does not start, the version before is put back by itself. <return-ok> is
# core's word that the version before can read the database the new one leaves. Where that fails
# or is not so, RECOVER.txt beside the backup says how to go back by hand.
#
# Environment: PROJ (the compose project), WORKDIR (the deployment's directory, mounted at the path
# the host knows it by, because compose writes that path into every container it makes), REPO (where
# the images are), CENSUS_REGISTRY_TOKEN, CENSUS_UPGRADE_MIN_FREE_BYTES.
#
# Every state, step and error written here is a word core knows (`upgrade_run_test.rs` checks that); only
# `detail` is free text.
set -u
umask 077
MODE="$1"; RUN="$2"; TAG="$3"; PLAN="${4:-}"; PG_OK="${5:-0}"; RETURN_OK="${6:-0}"
S=/status
START="$(date +%s)"
STEP=start
FROM=
BACKUP=
DONE=0

# --- Saying how it goes ---

# Makes a command's output safe inside a one-line JSON string. The end of it says what went wrong.
sanitize() { tr -c ' -~' ' ' | tr -d '"\\' | tail -c 300; }
json_or_null() { if [ -n "$1" ]; then printf '"%s"' "$1"; else printf null; fi; }

put() { # <state> [error] [detail]
  printf '{"v":1,"id":"%s","mode":"%s","tag":"%s","from":%s,"state":"%s","step":"%s","error":%s,"detail":%s,"backup":%s,"started_at":%s,"updated_at":%s}\n' \
    "$RUN" "$MODE" "$TAG" "$(json_or_null "$FROM")" "$1" "$STEP" "$(json_or_null "${2:-}")" \
    "$(json_or_null "${3:-}")" "$(json_or_null "$BACKUP")" "$START" "$(date +%s)" >"$S/status.json.tmp"
  chmod 644 "$S/status.json.tmp"
  mv "$S/status.json.tmp" "$S/status.json"
}
step() { STEP="$1"; put running; }
fail() { DONE=1; put failed "$1" "${2:-}"; exit 1; }
succeed() { DONE=1; put succeeded; }
trap '[ "$DONE" = 1 ] || put failed unexpected' EXIT
trap 'exit 1' TERM INT

# --- What is here ---

cid_of() { docker ps -q -f "label=com.docker.compose.project=$PROJ" -f "label=com.docker.compose.service=$1" | head -1; }
image_of() { docker inspect -f '{{.Config.Image}}' "$(cid_of "$1")" 2>/dev/null; }

# Files are rewritten in place, so their owner and mode stay the host's.
cd "$WORKDIR" 2>/dev/null && [ -f docker-compose.deploy.yml ] && [ -f .env ] \
  || fail directory "$WORKDIR"

# compose <file> <args...>: always this project, with the deployment's own additions.
compose() {
  f="$1"; shift
  if [ -f docker-compose.local.yml ]; then
    docker compose -p "$PROJ" --project-directory "$WORKDIR" -f "$f" -f docker-compose.local.yml "$@"
  else
    docker compose -p "$PROJ" --project-directory "$WORKDIR" -f "$f" "$@"
  fi
}

# The smaller of the two places written to: Docker's storage (this container's own layer lives
# there) and the deployment's directory. Empty when `df` says nothing usable.
free_kb() {
  for p in / "$WORKDIR"; do
    df -P -k "$p" 2>/dev/null | awk 'NR==2 && $4 ~ /^[0-9]+$/ {print $4}'
  done | sort -n | head -1
}
# An unmeasurable disk is not a full one, so it passes.
need_kb() {
  have="$(free_kb)"
  [ -z "$have" ] || [ "$have" -ge "$1" ] \
    || fail disk "$((have / 1024)) MB free, $(($1 / 1024)) MB needed"
}

CORE="$REPO/census-core:$TAG"
WEB="$REPO/census-web:$TAG"
FROM="$(image_of core)"
FROM="${FROM##*:}"
echo "$FROM" | grep -Eq '^[0-9A-Za-z._-]{1,80}$' || FROM=
PG_CID="$(cid_of postgres)"

# --- plan ---

# The registry's token, for pulls only. Docker's own client reads it from this file.
sign_in() {
  [ -n "${CENSUS_REGISTRY_TOKEN:-}" ] || return 0
  mkdir -p /tmp/docker
  printf '{"auths":{"%s":{"auth":"%s"}}}\n' "${REPO%%/*}" \
    "$(printf 'x:%s' "$CENSUS_REGISTRY_TOKEN" | base64 | tr -d '\n')" >/tmp/docker/config.json
  export DOCKER_CONFIG=/tmp/docker
}

# <image> → "<commit> <profile>"
provenance() {
  docker run --rm --network none --entrypoint cat "$1" /etc/census-source-ref /etc/census-build-profile \
    2>/dev/null | tr '\n' ' ' | sed 's/ $//'
}

take_composition() {
  c="$(docker create "$CORE" 2>/tmp/err)" || fail image "$(sanitize </tmp/err)"
  docker cp "$c:/usr/share/census/docker-compose.deploy.yml" /tmp/target.yml >/tmp/err 2>&1
  r=$?
  docker rm "$c" >/dev/null 2>&1
  [ "$r" = 0 ] || fail image "$(sanitize </tmp/err)"
}

# The new composition with this host's own `.env`: a missing required setting is found here, and
# nowhere earlier. Prints nothing of it, since it holds the database password.
check_composition() {
  CENSUS_IMAGE_TAG="$TAG" compose /tmp/target.yml config --images >/tmp/images 2>/tmp/err \
    || fail compose "$(sanitize </tmp/err)"
  grep -qxF "$CORE" /tmp/images && grep -qxF "$WEB" /tmp/images \
    || fail compose "CENSUS_IMAGE_REPO"
}

# Sets PG_FROM and PG_TO. Another major version cannot read the data directory, so it is refused.
check_postgres() {
  PG_FROM="$(image_of postgres)"
  PG_TO="$(CENSUS_IMAGE_TAG="$TAG" compose /tmp/target.yml config --images postgres 2>/dev/null | head -1)"
  [ -n "$PG_FROM" ] && [ -n "$PG_TO" ] || fail postgres "$PG_FROM $PG_TO"
  a="${PG_FROM##*:}"; b="${PG_TO##*:}"
  [ "${a%%[!0-9]*}" = "${b%%[!0-9]*}" ] || fail postgres_major "$PG_FROM -> $PG_TO"
}

plan() {
  rm -f "$S/plan.json"
  step check
  min="${CENSUS_UPGRADE_MIN_FREE_BYTES:-}"
  case "$min" in '' | *[!0-9]*) min=2147483648 ;; esac
  need_kb "$((min / 1024))"

  step pull
  sign_in
  unset CENSUS_REGISTRY_TOKEN
  for i in "$CORE" "$WEB"; do
    docker pull -q "$i" >/tmp/err 2>&1 || fail pull "$(sanitize </tmp/err)"
  done

  step plan
  made="$(provenance "$CORE")"
  [ -n "$made" ] && [ "$made" = "$(provenance "$WEB")" ] || fail image "$made / $(provenance "$WEB")"
  [ "${made##* }" = release ] || fail image "$made"
  take_composition
  check_composition
  check_postgres
  # Whatever else it runs is fetched now, so that nothing is left to fetch once things stop.
  sort -u /tmp/images | while read -r i; do
    docker image inspect "$i" >/dev/null 2>&1 || docker pull -q "$i" >/tmp/err 2>&1 || exit 1
  done || fail pull "$(sanitize </tmp/err)"
  docker run --rm --network none "$CORE" migrations >/tmp/listing 2>/tmp/err \
    || fail image "$(sanitize </tmp/err)"

  printf '{"v":1,"id":"%s","tag":"%s","made_at":%s,"commit":"%s","core_image":"%s","web_image":"%s","postgres_from":"%s","postgres_to":"%s","listing":%s}\n' \
    "$RUN" "$TAG" "$(date +%s)" "${made%% *}" \
    "$(docker image inspect -f '{{.Id}}' "$CORE")" "$(docker image inspect -f '{{.Id}}' "$WEB")" \
    "$PG_FROM" "$PG_TO" "$(cat /tmp/listing)" >"$S/plan.json.tmp"
  chmod 644 "$S/plan.json.tmp"
  mv "$S/plan.json.tmp" "$S/plan.json"
  succeed
}

# --- apply ---

planned() { sed -n "s/.*\"$1\":\"\{0,1\}\([^\",}]*\).*/\1/p" "$S/plan.json" 2>/dev/null | head -1; }

# Everything an `apply` changes on the host, kept beside the database's copy.
back_up() {
  [ -n "$PG_CID" ] || fail backup "postgres"
  size="$(docker exec "$PG_CID" psql -U census -d census -tAc 'SELECT pg_database_size(current_database())' 2>/tmp/err)"
  case "$size" in '' | *[!0-9]*) fail backup "$(sanitize </tmp/err)" ;; esac
  need_kb "$((size / 1024 + 524288))"
  BACKUP="census-backup-$(date -u +%Y%m%dT%H%M%SZ)"
  mkdir "$BACKUP" 2>/tmp/err || fail backup "$(sanitize </tmp/err)"
  cp docker-compose.deploy.yml "$BACKUP/docker-compose.deploy.yml" && cp .env "$BACKUP/env" \
    || fail backup "$BACKUP"
  docker exec "$PG_CID" pg_dump -U census -d census -Fc >"$BACKUP/census.dump" 2>/tmp/err \
    || fail backup "$(sanitize </tmp/err)"
  # A dump cut short does not list.
  docker exec -i "$PG_CID" pg_restore -l <"$BACKUP/census.dump" >/dev/null 2>/tmp/err \
    || fail backup "$(sanitize </tmp/err)"
  local_file=
  [ -f docker-compose.local.yml ] && local_file=" -f docker-compose.local.yml"
  cat >"$BACKUP/RECOVER.txt" <<TXT
Taken before moving from ${FROM:-an unknown version} to $TAG. It is on the same disk as the
database, so it is a way back, not a backup against losing this host.

To go back to ${FROM:-the version before}, keeping every row, run as root:

  cd '$WORKDIR'
  cat $BACKUP/docker-compose.deploy.yml > docker-compose.deploy.yml
  cat $BACKUP/env > .env
  docker compose -p $PROJ -f docker-compose.deploy.yml$local_file up -d

Only to put the DATA back as it was then, losing everything written since, run this as well:

  docker compose -p $PROJ -f docker-compose.deploy.yml$local_file stop core web
  docker exec $PROJ-postgres-1 dropdb -U census --force census
  docker exec $PROJ-postgres-1 createdb -U census census
  docker exec -i $PROJ-postgres-1 pg_restore -U census -d census < $BACKUP/census.dump
  docker compose -p $PROJ -f docker-compose.deploy.yml$local_file up -d

census.dump and env hold secrets. Only root can read them.
TXT
}

# Core records an intake run it was stopped in as cut short, and what it read stays half in.
wait_for_intake() {
  n=0
  while :; do
    r="$(docker exec "$PG_CID" psql -U census -d census -tAc "SELECT count(*) FROM source_runs WHERE status = 'running'" 2>/dev/null)"
    [ "$r" = 0 ] && return
    n=$((n + 1))
    [ "$n" -lt 60 ] || fail intake_running
    sleep 2
  done
}

set_tag() {
  if grep -q '^CENSUS_IMAGE_TAG=' .env; then
    sed "s/^CENSUS_IMAGE_TAG=.*/CENSUS_IMAGE_TAG=$TAG/" .env >/tmp/env
  else
    { cat .env; echo; echo "CENSUS_IMAGE_TAG=$TAG"; } >/tmp/env
  fi
  [ -s /tmp/env ] && cat /tmp/env >.env
}

health_of() { docker inspect -f '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{end}}' "$(cid_of "$1")" 2>/dev/null; }
running_provenance() {
  docker exec "$(cid_of "$1")" cat /etc/census-source-ref /etc/census-build-profile 2>/dev/null | tr '\n' ' ' | sed 's/ $//'
}

# Not `cid_of`: a core that cannot start is often between two restarts.
any_core() { docker ps -aq -f "label=com.docker.compose.project=$PROJ" -f "label=com.docker.compose.service=core" | head -1; }

start() { compose docker-compose.deploy.yml up -d --no-build --remove-orphans >/tmp/err 2>&1; }

# runs <provenance>: holds until that is what runs. What is running, not what was asked for: a
# green `up` can leave an old binary in place.
#
# A core that keeps dying is given up on at its fifth restart. One that is alive but silent may be
# changing a large table, and has 10 minutes.
runs() {
  since="$(date +%s)"
  again=1
  while [ "$(($(date +%s) - since))" -lt 600 ]; do
    if [ "$(health_of core)" = "running healthy" ]; then
      if [ "$(running_provenance core)" = "$1" ] && [ "$(running_provenance web)" = "$1" ]; then
        return 0
      fi
      # Core took longer to start than compose waits for, so web was left behind.
      if [ "$again" = 1 ]; then
        again=0
        start
      fi
    fi
    restarts="$(docker inspect -f '{{.RestartCount}}' "$(any_core)" 2>/dev/null)"
    [ "${restarts:-0}" -lt 5 ] || return 1
    sleep 3
  done
  return 1
}

files_back() { cat "$BACKUP/docker-compose.deploy.yml" >docker-compose.deploy.yml && cat "$BACKUP/env" >.env; }

# The new core does not start, and the WebUI went with it: puts the version before back. Only the
# containers and the two files. The database is not written back, so no row is lost.
give_up() {
  why="$(docker logs --tail 2 "$(any_core)" 2>&1 | sed 's/\x1b\[[0-9;]*m//g' | sanitize)"
  [ "$RETURN_OK" = 1 ] && [ -n "$BEFORE" ] || fail not_healthy "$why"
  step return
  files_back || fail not_healthy "$why"
  start
  runs "$BEFORE" || fail not_healthy "$why"
  fail returned "$why"
}

# After success only, and best effort. Two releases stay (this one and the one before) and the two
# newest backups: the newest may have been taken after a first try had already changed the schema.
clean_up() {
  for name in census-core census-web; do
    docker image ls --format '{{.Tag}}' "$REPO/$name" 2>/dev/null \
      | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' | while read -r t; do
        [ "$t" = "$TAG" ] || [ "$t" = "$FROM" ] || docker rmi "$REPO/$name:$t" >/dev/null 2>&1
      done
  done
  # The name carries the time, which a copy or a restore cannot change as it does a file's date.
  ls -d census-backup-*Z 2>/dev/null | sort -r | tail -n +3 | while read -r d; do
    case "$d" in census-backup-*/*) ;; census-backup-*Z) rm -rf "./$d" ;; esac
  done
}

apply() {
  step check
  unset CENSUS_REGISTRY_TOKEN
  made="$(planned made_at)"
  case "$made" in '' | *[!0-9]*) fail plan_expired ;; esac
  [ "$(planned id)" = "$PLAN" ] && [ "$(planned tag)" = "$TAG" ] \
    && [ "$(($(date +%s) - made))" -lt 3600 ] || fail plan_expired
  # The images that were looked at, not whatever the tag names by now.
  [ "$(docker image inspect -f '{{.Id}}' "$CORE" 2>/dev/null)" = "$(planned core_image)" ] \
    && [ "$(docker image inspect -f '{{.Id}}' "$WEB" 2>/dev/null)" = "$(planned web_image)" ] \
    || fail plan_expired
  take_composition
  check_composition
  check_postgres
  [ "$PG_FROM" = "$PG_TO" ] || [ "$PG_OK" = 1 ] || fail postgres_change "$PG_FROM -> $PG_TO"

  step backup
  back_up
  step wait
  wait_for_intake

  BEFORE="$(running_provenance core)"
  step switch
  if ! { cat /tmp/target.yml >docker-compose.deploy.yml && set_tag; }; then
    files_back
    fail switch "$BACKUP"
  fi
  # Its exit status is not the verdict: it also fails when core only takes long to migrate.
  start

  step verify
  runs "$(planned commit) release" || give_up
  rm -f "$S/plan.json"
  succeed
  clean_up
}

case "$MODE" in
  plan) plan ;;
  apply) apply ;;
  *) fail rejected ;;
esac
