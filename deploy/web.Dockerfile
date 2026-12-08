# Clipshare frontend (static files). Build from the repo root:  docker compose build web
FROM nginx:alpine

COPY frontend/ /usr/share/nginx/html/
COPY deploy/nginx.conf /etc/nginx/conf.d/default.conf
COPY --chmod=755 deploy/web-config.sh /docker-entrypoint.d/40-clipshare-config.sh
