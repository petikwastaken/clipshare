#!/usr/bin/env python3
"""Local dev server for the Clipshare frontend.

Serves the frontend/ folder over HTTPS on https://127.0.0.1:8080.
Uses the same certificate as the backend (../backend/cert.pem and key.pem),
so both the frontend and backend run on https and the `relace` cookie works.

How to run (from the frontend/ folder):
    python3 dev-server.py
Optionally another port:
    python3 dev-server.py 8443   (the port then has to be in ALLOWED_CORS_ORIGINS too)

Files are sent with Cache-Control: no-store, so you don't have to
bump ?v=... locally, just refresh the page.
"""
import http.server
import os
import ssl
import sys

HOST = "127.0.0.1"  # not localhost, the cookie has to match the backend on 127.0.0.1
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
        # Same as on Cloudflare Pages: /spa -> spa.html (query and hash stay).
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
