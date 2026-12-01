# Workshop shop demo

Run from the `examples` directory:

```sh
docker compose up
```

Open [the shop](http://localhost:8080). MySQL starts empty on the first run. A PHP migration container creates the schema and seeds 50,000 products before the web apps start.

1. Sign in as `buyer@example.com` with `oxidize-demo`. The retail account `retail@example.com` uses the same password.
2. Add a product to your cart. Open **Search** and try `Bolt`. Rust reads the PHP cart and applies the trade account's 15% discount to net prices.
3. Choose **Ask for a quote**. Rust enqueues a PHP job in Redis. The PHP worker looks up the buyer and product, then sends the quote to [Mailpit](http://localhost:8025).

The demo publishes its HTTP, Redis, and Mailpit ports on loopback. If port 8080 is occupied, run `SHOP_PORT=18082 docker compose up` and open port 18082. The Compose file contains fixed local demo credentials.

| Request | App |
| --- | --- |
| `GET /search` | Rust with MiniJinja |
| `GET /search/api?q=Bolt` | Rust JSON |
| `POST /search/{id}/quote` | Rust verifies the PHP session and CSRF token, then enqueues the request |
| `GET /catalog/api?q=Bolt` | Equivalent PHP JSON search |
| Login, logout, cart, and catalog home | PHP |

See [routing.md](../docs/routing.md) for reverse proxy recipes.

## Benchmark

With the stack running, run `../scripts/benchmark-search.sh`. It compares the full guest JSON bodies before measuring sequentially with `oha`. Set `SHOP_PORT`, `PHP_URL`, `RUST_URL`, `CONNECTIONS`, or `DURATION` to change the endpoints and load. The defaults use 8 connections and a 10-second measurement after a 2-second warm-up.

### Measured on 2026-12-01

Docker Desktop on an Apple M5, with 8 vCPUs and 7.65 GiB assigned to Docker. The Compose stack used Caddy 2.11.9, PHP-FPM 8.4.28 behind Nginx, a Rust 1.99 release build, and MySQL 8.4.13 with 50,000 rows. The client was oha 1.17.0 on the host.

```sh
SHOP_PORT=18082 ../scripts/benchmark-search.sh
```

All runs used the guest query `q=Bolt` and returned the same 24 products. They include proxying, application middleware, querying MySQL, and encoding JSON. PHP ran its normal web session middleware.

| Run | Backend | HTTP 200 | Requests/s | p50 (ms) | p95 (ms) |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | PHP | 11,741 | 1,173.1 | 6.75 | 9.45 |
| 1 | Rust | 66,280 | 6,626.1 | 1.15 | 1.79 |
| 2 | PHP | 9,630 | 962.2 | 8.32 | 11.17 |
| 2 | Rust | 64,556 | 6,454.2 | 1.18 | 1.86 |
| 3 | PHP | 10,477 | 1,046.7 | 7.37 | 10.78 |
| 3 | Rust | 66,406 | 6,639.4 | 1.15 | 1.80 |
