# Clipshare backend – produkční image.
# Build z kořene repa:  docker build -f deploy/Dockerfile -t clipshare-backend .
# Kód v backend/ se nijak neupravuje; gunicorn si importuje `backend:app`
# (blok `if __name__ == "__main__"` s debug=True se v kontejneru nespouští).
FROM python:3.12-slim

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1

WORKDIR /app/backend

COPY backend/requirements.txt .
# gunicorn je jen produkční závislost, proto se nepřidává do backend/requirements.txt
RUN pip install -r requirements.txt gunicorn==23.0.0

COPY backend/ .

RUN useradd --system --no-create-home app
USER app

EXPOSE 8080

# /health ověřuje DB i úložiště; 503 = něco nejede
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD python -c "import urllib.request,sys; sys.exit(0 if urllib.request.urlopen('http://127.0.0.1:8080/health', timeout=4).status == 200 else 1)"

# Nahrávání jde přímo do úložiště, backend má jen krátké požadavky → 2 workery × 4 vlákna stačí
CMD ["gunicorn", "--bind", "0.0.0.0:8080", "--workers", "2", "--threads", "4", "--timeout", "60", "--access-logfile", "-", "backend:app"]
