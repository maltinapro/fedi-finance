# Multi-stage build of the FediFinance web app: build the static bundle with Node, serve it with unprivileged nginx
# (no shell logic at runtime, non-root, port 8080). Build from the frontend/ directory:
#   docker build -t fedifinance-web frontend
# Runtime configuration (OIDC issuer, client id, API URL) is the file /usr/share/nginx/html/config.json: mount your own
# (e.g. from a ConfigMap) instead of baking tenant settings into the image; see docs/frontend.md.

FROM node:26-alpine AS build
WORKDIR /src
COPY package.json package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci
COPY . .
RUN npm run build

# Exact tag (current stable line), not a floating one, so Renovate finds updates.
FROM nginxinc/nginx-unprivileged:1.31.7-alpine
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY security-headers.conf /etc/nginx/security-headers.conf
COPY --from=build /src/dist /usr/share/nginx/html
EXPOSE 8080
