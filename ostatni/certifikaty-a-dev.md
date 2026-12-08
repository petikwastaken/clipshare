# Certifikát, dev.sh a režimy (poznámka, 2026-12-08)

## Co je `backend/cert.pem`
Cloudflare **Origin CA** certifikát pro `clipshare.tech` a `*.clipshare.tech`, platný do 2041. Není to self-signed.
Věří mu jen Cloudflare, když se připojuje na server. Prohlížeč mu nevěří a na `127.0.0.1` nesedí ani jméno.
`key.pem` je soukromý klíč, oba soubory jsou v `.gitignore`.

## Kdy se používá
| Režim | Spojení na backend | Certifikát |
|---|---|---|
| Lokální vývoj | prohlížeč → `https://127.0.0.1:5000` | jen proto, že `dev-server.py` servíruje frontend přes HTTPS. Varování v prohlížeči se odklikne. |
| `dev.sh` | `cloudflared` → `https://localhost:8080` | zbytečný. Jméno nesedí, proto *No TLS Verify*. |
| Docker | `cloudflared` → `http://backend:8080` | nepoužívá se (gunicorn nespouští blok `__main__`) |

HTTPS od návštěvníka zajišťuje Cloudflare ve všech režimech s tunelem.
Lokálně by šlo i čisté HTTP na obou stranách: cookie `relace` má `Secure` jen v Discord Activity (`backend.py`).

## Volitelné: `dev.sh` bez certifikátu (úprava backendu, dělá autor)
`backend/backend.py`: přidat `import os` a v `app.run` dát
`ssl_context=None if os.getenv("DEV_HTTP") else context`.
Do `dev.sh` přidat `export DEV_HTTP=1`, v Cloudflare nastavit `http://localhost:8080`.

## Pozor
`dev.sh` vystavuje přes tunel do internetu server s `debug=True`. Debugger Flasku umí spouštět kód, chrání ho jen PIN.
