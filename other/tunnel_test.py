import ssl
from flask import Flask, request

app = Flask(__name__)

@app.route('/')
def index():
    user_ip = request.headers.get('CF-Connecting-IP', request.remote_addr)
    return f"Ahoj! Spojení je plně šifrované přes Cloudflare s ECC. Tvoje IP: {user_ip}"

if __name__ == '__main__':
    # Create a standard modern SSL server context
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    
    # Load the certificate and the private ECC key
    context.load_cert_chain('cert.pem', 'key.pem')
    
    # Only allow the secure TLS versions (1.2 and 1.3) that Cloudflare uses
    context.options |= ssl.OP_NO_TLSv1 | ssl.OP_NO_TLSv1_1

    # Run Flask on port 8080 without hardcoded ciphers
    app.run(
        host='0.0.0.0', 
        port=8080, 
        ssl_context=context
    )
