# Papamo website icons

The pVault desktop app sends a bare, normalized hostname as the text body of an anonymous HTTPS POST to `https://icons.papamo.dev/v1/icon`. It never falls back to a direct website request. The edge sees the client IP and requested hostname. Keep access logs, request tracing, body capture and analytics off. The dedicated virtual host strips incoming headers. Avoid installing any gateway that records this traffic.

The Rust service has no account, database or filesystem credentials. It requests only `/favicon.ico` using HTTPS on port 443, pins a public IPv4 address, disables redirects and re-encodes bounded PNG/ICO images as PNG thumbnails. The in-memory cache holds up to 4,096 hashed hostname keys, with a 30-day lifetime for images and one day for confirmed misses. Eviction and restarts can shorten those periods. Hashes are not anonymous. A third party could infer recent use of a domain from response timing. Timeouts and service errors do not create negative cache entries.

## Install on a Linux nginx host

1. Point the DNS-only A record for `icons.papamo.dev` at the server. Install `deploy/icons-acme.conf` under `/etc/nginx/conf.d/`, create the webroot `/var/www/pvault-icons/.well-known/acme-challenge`, and run `nginx -t` before reloading nginx. Install `deploy/renew-icons` as executable `/etc/letsencrypt/renewal-hooks/deploy/pvault-icons`. Issue the certificate with `certbot certonly --webroot -w /var/www/pvault-icons -d icons.papamo.dev`. Leave the HTTP challenge location enabled for renewals.
2. Run `cargo build --release --locked --manifest-path site-icons/Cargo.toml --features server` on Linux. Install `site-icons/target/release/pvault-icons` as `/usr/local/bin/pvault-icons` with mode 0755.
3. Install `deploy/pvault-icons.service` in `/etc/systemd/system/`, run `systemctl daemon-reload` and `systemctl enable --now pvault-icons`. The service binds only 127.0.0.1:47839. Allow outbound DNS and public HTTPS. Restrict access to internal networks at the host firewall as defense in depth.
4. Install `deploy/icons.conf` under `/etc/nginx/conf.d/`. Run `nginx -t` before reloading nginx. Check that upstream infrastructure does not log client requests.
5. From the repository root run `cargo test --locked --manifest-path desktop-ui/Cargo.toml public_icon -- --ignored` to check a public fixture through the deployed endpoint before publishing the client.

Run the offline contract tests with `cargo test --locked --manifest-path site-icons/Cargo.toml --features server`.
