# syntax=docker/dockerfile:1
# census-web image: the built WebUI served by nginx, which also forwards /api/ and /readyz to
# census-core. Built with web/ as the context:
#   docker build -f docker/census-web.Dockerfile -t census-web:dev ./web

FROM node:22-alpine AS build
WORKDIR /app
COPY package*.json ./
RUN --mount=type=cache,target=/root/.npm npm ci
ARG SOURCE_REF=unknown
# `release` only when /release builds a tag, as in the core image (ADR-025 decision 10).
ARG BUILD_PROFILE=dev
RUN echo "${SOURCE_REF}" > /etc/census-source-ref \
 && echo "${BUILD_PROFILE}" > /etc/census-build-profile
COPY . .
RUN npm run build

# Unprivileged nginx (uid 101, listens on 8080), the same base Yagra's web image uses.
FROM nginxinc/nginx-unprivileged:1.30.6-alpine AS runtime
LABEL org.opencontainers.image.source=https://github.com/horryworks/Yagra-Census
COPY nginx.conf /etc/nginx/conf.d/default.conf
COPY nginx-security-headers.conf /etc/nginx/census-security-headers.conf
COPY nginx-proxy-core.conf /etc/nginx/census-proxy-core.conf
COPY --from=build /etc/census-source-ref /etc/census-build-profile /etc/
COPY --from=build /app/dist /usr/share/nginx/html
EXPOSE 8080
