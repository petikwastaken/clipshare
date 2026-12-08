# Clipshare Discord bot. Build from the repo root:  docker compose build bot
FROM python:3.12-slim

ENV PYTHONUNBUFFERED=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1

WORKDIR /app
COPY bot/requirements.txt .
RUN pip install -r requirements.txt
COPY bot/ .

RUN useradd --system --no-create-home app
USER app

CMD ["python", "bot.py"]
