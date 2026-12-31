FROM --platform=$BUILDPLATFORM node:26.15.1-alpine3.25@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS build

WORKDIR /app

COPY package*.json ./

RUN npm ci

COPY . .

RUN npm run build

# The Content-Security-Policy is derived from the built pages.
RUN node docker/generate-csp.mjs dist/ferrisgit-website/browser /app/content-security-policy.conf

FROM nginx:alpine3.24@sha256:25a0ee122bb000ec1286aa01f6dd34c8e01fb1a2c730e723398c513093cdc2c8 AS runtime

# The base image lags behind Alpine's security fixes, so the pipeline's Trivy and Grype scans fail on libraries that
# are already fixed upstream. Take the current packages, and drop the welcome and error pages the image ships with, and
# curl: nothing here uses it, and Alpine leaves its advisories open for long.
RUN apk upgrade --no-cache && apk del --no-cache curl && rm -rf /usr/share/nginx/html/*

COPY docker/nginx.conf /etc/nginx/nginx.conf
COPY docker/security-headers.conf /etc/nginx/security-headers.conf
COPY --from=build /app/content-security-policy.conf /etc/nginx/content-security-policy.conf
COPY --from=build /app/dist/ferrisgit-website/browser /usr/share/nginx/html

# uid 101, which the Helm chart sets too. nginx only writes to /tmp, so the root filesystem can be read-only.
USER nginx

EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD wget -q -O /dev/null http://127.0.0.1:8080/healthz || exit 1

# The base image's entrypoint rewrites files under /etc/nginx at start, which a read-only filesystem refuses.
ENTRYPOINT []
CMD ["nginx", "-g", "daemon off;"]
