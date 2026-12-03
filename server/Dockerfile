FROM node:22-alpine
WORKDIR /app
COPY package.json server.mjs ./
USER node
EXPOSE 8080
ENV PORT=8080 UPDATE_FILE=/srv/releases/relay-update.json
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s CMD wget -qO- http://127.0.0.1:8080/health >/dev/null || exit 1
CMD ["node", "server.mjs"]
