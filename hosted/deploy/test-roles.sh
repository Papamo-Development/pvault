#!/bin/sh
# Run a release candidate in a disposable Debian PostgreSQL cluster. Never
# borrow a connection from the live regional login, even during concurrent tests.
set -eu
binary=$(realpath "$1")
deploy=$(dirname "$(realpath "$0")")
pg_virtualenv -t sh -eu -s -- "$binary" "$deploy" <<'TEST'
binary=$1
deploy=$2
stage=$(mktemp -d /var/tmp/psms-quota.XXXXXXXX)
pid=''
cleanup() {
 if test -n "$pid"; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
 rm -f "$stage/pgpass" "$stage/identity-key" "$stage/psms-hosted"
 rmdir "$stage"
}
trap cleanup EXIT
test -z "$(ss -Hltn 'sport = :47839')"
test -n "$PGPORT"
test -n "$PGPASSWORD"
umask 077
# Production gives each region six connections including the event listener.
export PVAULT_QA_PASS=$(openssl rand -hex 32)
psql -Xq -v ON_ERROR_STOP=1 <<'SQL'
\getenv qa_pass PVAULT_QA_PASS
CREATE ROLE psms_runtime LOGIN CONNECTION LIMIT 6 PASSWORD :'qa_pass';
CREATE ROLE psms_hosted LOGIN PASSWORD :'qa_pass';
CREATE DATABASE psms_qa_roles OWNER psms_hosted;
SQL
export PSMS_TEST_DATABASE=psms_qa_roles
PGUSER=psms_hosted PGPASSWORD="$PVAULT_QA_PASS" psql -Xq -v ON_ERROR_STOP=1 -d "$PSMS_TEST_DATABASE" <"$deploy/../schema.sql"
psql -Xq -v ON_ERROR_STOP=1 -d "$PSMS_TEST_DATABASE" -c 'GRANT SELECT, INSERT, UPDATE, DELETE ON accounts,sessions,archived_messages TO psms_runtime; GRANT USAGE ON ALL SEQUENCES IN SCHEMA public TO psms_runtime'
export PSMS_HOSTED_PORT=47839 PSMS_HOSTED_PGPASS="$stage/pgpass" PSMS_HOSTED_IDENTITY_KEY="$stage/identity-key"
printf '127.0.0.1:%s:%s:psms_runtime:%s\n' "$PGPORT" "$PSMS_TEST_DATABASE" "$PVAULT_QA_PASS" >"$PSMS_HOSTED_PGPASS"
openssl rand -hex 32 >"$PSMS_HOSTED_IDENTITY_KEY"
install -m755 "$binary" "$stage/psms-hosted"
chown psms_hosted "$stage/pgpass" "$stage/identity-key"
chmod 711 "$stage"
export PGUSER=psms_hosted PGPASSWORD="$PVAULT_QA_PASS"
unset PVAULT_QA_PASS
runuser -u psms_hosted -- "$stage/psms-hosted" &
pid=$!
curl -fsS --retry 5 --retry-all-errors http://127.0.0.1:47839/free/v1/readyz
python3 "$deploy/smoke.py"
TEST
