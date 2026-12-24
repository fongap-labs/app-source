FROM node:24-alpine

WORKDIR /app

ARG BATON_VERSION=0.0.0
LABEL org.opencontainers.image.title="Baton" \
      org.opencontainers.image.description="Baton smart AI entitlement gateway" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${BATON_VERSION}"

ENV NODE_ENV=production

COPY package.json README.md ./
COPY assets ./assets
COPY src ./src

USER node

CMD ["node", "src/server.mjs"]
