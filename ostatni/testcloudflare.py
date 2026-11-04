import ssl
from flask import Flask, request

app = Flask(__name__)

@app.route('/')
def index():
    user_ip = request.headers.get('CF-Connecting-IP', request.remote_addr)
    return f"Ahoj! Spojení je plně šifrované přes Cloudflare s ECC. Tvoje IP: {user_ip}"

if __name__ == '__main__':
    # Vytvoříme standardní moderní SSL server kontext
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    
    # Načteme certifikát a privátní ECC klíč
    context.load_cert_chain('cert.pem', 'key.pem')
    
    # Povolíme pouze bezpečné verze TLS (1.2 a 1.3), které Cloudflare používá
    context.options |= ssl.OP_NO_TLSv1 | ssl.OP_NO_TLSv1_1

    # Spustíme Flask na portu 8080 bez natvrdo zadaných ciphers
    app.run(
        host='0.0.0.0', 
        port=8080, 
        ssl_context=context
    )
