# Observability, backups and alerts (free MVP, C25)

No paid service is required. The operator's own cron/systemd timer, the
container logs, and any free uptime checker are enough for the MVP.

## Health dashboard (minimal)

- Unauthenticated `GET /health` returns exactly `{"status":"ok"}` (C15) —
  point a free uptime checker at it; alert on non-200 or `unavailable`
  for 2 consecutive checks.
- Authenticated health shows component detail (postgres/valkey/chains);
  the existing dashboard is the human view. No new dashboard service.

## Structured logs

One JSON object per line on stdout for operator events, e.g.
`{"event":"backup","result":"ok","file":"sweeproute-....sql.gz"}` and
`{"event":"restore","result":"ok","target":"sweeproute"}`.
Rules: event + result + identifiers only; never secret values, tokens,
database URLs, or webhook secrets (C13/C22). Ship with `docker logs` /
journald; grep `'"result":"fail"'` or non-zero cron exits for alerts.

## Backups and restore drill

- Daily (operator cron): `docker exec sweeproute-node
  /usr/local/bin/sweeproute-backup.sh` — atomic temp+rename, `gzip -t`,
  `.sha256` sidecar, `0600`, retention `BACKUP_RETENTION_DAYS` (default
  14, own pattern only). Each file backup also writes
  `<backup>.secrets.tar.gz` (`0600`, sha256 sidecar): the secret-manager
  files the database references by `secret://` name only, without which
  a restored database cannot use its TOTP/webhook secrets. Treat the
  pair as one backup set. Copy both off-host with the operator's
  existing free storage; encrypt before off-host transfer (age/gpg, key
  in the operator's secret manager, never in this repo). Streaming
  backup (`-`) is database-only and warns on stderr.
- Alert if the newest `sweeproute-*.sql.gz` is older than 26 hours or the
  backup cron exits non-zero — a silent backup failure is the failure.
- Restore drill (CI smoke + operator monthly): restore the newest backup
  into scratch DB `SWEEPROUTE_RESTORE_DB=sweeproute_drill`, check row
  counts, drop it; the drill verifies the secret archive but never
  extracts it over live secrets. Live restore needs
  `SWEEPROUTE_RESTORE_CONFIRM=restore`, auto-takes `pre-restore-*.sql.gz`
  plus `.secrets.tar.gz` snapshots first, and restores the secret set
  owner-only after the database restore succeeds.

## Alert list (MVP)

| Signal | Source | Action |
|---|---|---|
| `/health` unavailable x2 | uptime checker | check container + postgres |
| backup age > 26h / cron fail | cron + file mtime | rerun backup, check disk |
| dead-lettered webhooks > 0 | dashboard deliveries | fix endpoint, manual retry |
| sweep `submission_unknown` | dashboard/logs | reconcile on-chain before any requeue (C8) |
| disk > 85% | host cron `df` | prune backups/logs |
