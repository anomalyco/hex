#!/usr/bin/env bash
# with-secrets.sh NAME=<secret id>... -- <command>...
# Reads each AWS Secrets Manager secret using step-scoped AWS credentials, masks
# every line for GitHub Actions logs, drops the AWS credentials from env, and
# execs <command> with only the requested secret variables exported.
set -euo pipefail

die() {
  echo "::error::$*" >&2
  exit 1
}

for name in AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN; do
  [[ -n "${!name:-}" ]] || die "$name is not set; pass configure-aws-credentials outputs to this step."
done

while [[ $# -gt 0 && "$1" != -- ]]; do
  name="${1%%=*}"
  id="${1#*=}"
  [[ "$name" =~ ^[A-Z][A-Z0-9_]*$ && "$id" != "$1" && -n "$id" ]] || die "Expected NAME=<secret id>, not $1."
  value="$(aws secretsmanager get-secret-value --region us-east-1 --secret-id "$id" \
    --query SecretString --output text)" || die "Could not read secret $id."
  [[ -n "$value" && "$value" != None ]] || die "Secret $id is empty."
  while IFS= read -r line; do
    [[ -z "$line" ]] || echo "::add-mask::$line"
  done <<< "$value"
  export "$name=$value"
  shift
done

[[ "${1:-}" == -- && $# -gt 1 ]] || die "Usage: with-secrets.sh NAME=<secret id>... -- <command>..."
shift
unset AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN value
exec "$@"