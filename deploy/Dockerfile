# Clipshare backend, production image.
# Build from the repo root:  docker compose build backend
# The code in backend/ isn't changed in any way; gunicorn imports `backend:app`
# (the `if __name__ == "__main__"` block with debug=True doesn't run in the container).
FROM python:3.12-slim

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1

WORKDIR /app/backend

COPY backend/requirements.txt .
# gunicorn is only needed in production, that's why it's not in backend/requirements.txt
RUN pip install -r requirements.txt gunicorn==23.0.0

COPY backend/ .

RUN useradd --system --no-create-home app
USER app

EXPOSE 8080

# /health checks both the DB and the storage; 503 = something is down
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD python -c "import urllib.request,sys; sys.exit(0 if urllib.request.urlopen('http://127.0.0.1:8080/health', timeout=4).status == 200 else 1)"

# Uploads go straight to the storage, the backend only gets short requests -> 2 workers x 4 threads is enough
CMD ["gunicorn", "--bind", "0.0.0.0:8080", "--workers", "2", "--threads", "4", "--timeout", "60", "--access-logfile", "-", "backend:app"]
