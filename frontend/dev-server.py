#!/usr/bin/env python3
"""Lokální vývojový server pro frontend Clipshare.

Servíruje složku frontend/ přes HTTPS na https://127.0.0.1:8080.
Používá stejný certifikát jako backend (../backend/cert.pem a key.pem),
takže frontend i backend běží oba na https a cookie `relace` funguje.

Spuštění (ze složky frontend/):
    python3 dev-server.py
Volitelně jiný port:
    python3 dev-server.py 8443   (port pak musí být i v ALLOWED_CORS_ORIGINS)

Soubory se posílají s Cache-Control: no-store, takže lokálně není potřeba
zvedat ?v=… – stačí obnovit stránku.
"""
import http.server
import os
import ssl
import sys

HOST = "127.0.0.1"  # ne localhost – cookie musí sedět s backendem na 127.0.0.1
PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8080
ROOT = os.path.dirname(os.path.abspath(__file__))
CERT_DIR = os.path.join(ROOT, "..", "backend")
CERT = os.path.join(CERT_DIR, "cert.pem")
KEY = os.path.join(CERT_DIR, "key.pem")


class Handler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".js": "text/javascript",
        ".json": "application/json",
        ".svg": "image/svg+xml",
        ".webmanifest": "application/manifest+json",
    }

    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=ROOT, **kwargs)

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_GET(self):
        # Jako na Cloudflare Pages: /spa → spa.html (query a hash zůstanou).
        path, sep, query = self.path.partition("?")
        if path == "/spa":
            self.path = "/spa.html" + sep + query
        super().do_GET()


def main():
    missing = [p for p in (CERT, KEY) if not os.path.isfile(p)]
    if missing:
        sys.exit("Chybí certifikát: " + ", ".join(os.path.normpath(p) for p in missing))

    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(CERT, KEY)
    server = http.server.ThreadingHTTPServer((HOST, PORT), Handler)
    server.socket = ctx.wrap_socket(server.socket, server_side=True)

    print(f"Frontend: https://{HOST}:{PORT}/spa.html")
    print(f"Backend musí běžet na https://{HOST}:5000 (python backend.py ve složce backend/).")
    print("Poprvé v prohlížeči potvrď varování o certifikátu u obou adres. Ctrl+C = konec.")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print()


if __name__ == "__main__":
    main()
