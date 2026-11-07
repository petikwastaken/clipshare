"""
SKRIPT PRO HOSTOVANI API I FE NA JEDNOM PORTU S TLS
"""
import ssl
import requests
from flask import Flask, request, send_from_directory
from werkzeug.exceptions import NotFound
app = Flask(__name__)

# Složka, kde máš svůj index.html a statické soubory
FRONTEND_FOLDER = '../frontend'

@app.route('/', defaults={'path': ''}, methods=['GET', 'POST', 'PUT', 'DELETE', 'OPTIONS'])
@app.route('/<path:path>', methods=['GET', 'POST', 'PUT', 'DELETE', 'OPTIONS'])
def router(path):
    # Vytáhneme si z hlavičky název domény, na kterou uživatel jde (převádíme na malé znaky)
    host = request.headers.get('Host', '').lower()

    # 1. SCÉNÁŘ: Uživatel jde na subdoménu api.clipshare.tech
    if host.startswith('api.'):
        # Sestavíme URL pro tvůj původní backend.py na portu 5000
        query_string = request.query_string.decode('utf-8')
        url = f"http://127.0.0.1:5000/{path}"
        if query_string:
            url += f"?{query_string}"
        
        # Odfiltrujeme nepotřebné hlavičky
        excluded_headers = ['content-encoding', 'content-length', 'transfer-encoding', 'connection', 'host']
        headers = {key: value for key, value in request.headers if key.lower() not in excluded_headers}
        
        # Přidáme reálnou IP adresu uživatele z Cloudflaru
        if 'CF-Connecting-IP' in request.headers:
            headers['X-Real-IP'] = request.headers['CF-Connecting-IP']
            headers['X-Forwarded-For'] = request.headers['CF-Connecting-IP']
            headers['X-Forwarded-Proto'] = 'https'

        # Přepošleme požadavek na backend.py
        response = requests.request(
            method=request.method,
            url=url,
            headers=headers,
            data=request.get_data(),
            cookies=request.cookies,
            allow_redirects=False
        )
        
        response_headers = [(key, value) for key, value in response.headers.items() if key.lower() not in excluded_headers]
        return (response.content, response.status_code, response_headers)

    # 2. SCÉNÁŘ: Uživatel jde na hlavní doménu clipshare.tech (nebo cokoliv jiného)
    else:
        # Prázdná cesta = hlavní stránka.
        # Konkrétní cesta = css, js, obrázek...
        filename = path or "index.html"

        try:
            return send_from_directory(FRONTEND_FOLDER, filename)
        except NotFound:
            return send_from_directory(FRONTEND_FOLDER, "404.html"), 404

if __name__ == '__main__':
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain('cert.pem', 'key.pem')
    
    # Spustíme router na portu 8080
    app.run(
        host='0.0.0.0', 
        port=8080, 
        ssl_context=context,
        threaded=True,
        debug=True  # Zapne auto-reload při změně kódu
    )
