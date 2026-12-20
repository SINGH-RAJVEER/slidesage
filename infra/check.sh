#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
shellcheck infra/*.sh
for script in infra/*.sh; do
	bash -n "$script"
done
