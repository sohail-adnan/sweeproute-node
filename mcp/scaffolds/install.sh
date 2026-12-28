#!/usr/bin/env bash
# Scaffold: install sweeproute-node from source (see installer.sh).
set -euo pipefail
cd "$(dirname "$0")/../.."
./installer.sh --check
./installer.sh install
./installer.sh --quick-config
echo "Install complete. Start the node with the generated .env, then verify: curl http://localhost:8080/health"
