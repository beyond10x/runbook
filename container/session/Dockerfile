# One headless Claude Code session from a brief file (container/session/README.md).
# Built by `task test:session-image`: the build context is a directory that holds only the static musl build of
# session-supervisor, made on the host with cargo.
FROM node:24.11.0-bookworm-slim@sha256:76d0ed0ed93bed4f4376211e9d8fddac4d8b3fbdb54cc45955696001a3c91152

ARG CLAUDE_CODE_VERSION=2.1.332
ARG REVISION=unknown
ARG SUPERVISOR_VERSION=unknown

RUN npm install --global --no-audit --no-fund "@anthropic-ai/claude-code@${CLAUDE_CODE_VERSION}" \
 && npm cache clean --force \
 && rm -rf /root/.npm /root/.config /tmp/* \
 && groupadd --gid 10001 session \
 && useradd --uid 10001 --gid 10001 --home-dir /session/home --no-create-home --shell /usr/sbin/nologin session \
 && mkdir -p /session/home/.claude /session/tmp /session/work /session/status \
 && chown -R 10001:10001 /session

COPY session-supervisor /usr/local/bin/session-supervisor

ENV HOME=/session/home \
    CLAUDE_CONFIG_DIR=/session/home/.claude \
    TMPDIR=/session/tmp \
    SESSION_WORK_DIR=/session/work \
    SESSION_STATUS_FILE=/session/status/status.json \
    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 \
    DISABLE_AUTOUPDATER=1

LABEL org.opencontainers.image.title="session-supervisor" \
      org.opencontainers.image.version="${SUPERVISOR_VERSION}" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.description="One headless Claude Code session from a brief file"

USER 10001:10001
WORKDIR /session/work
ENTRYPOINT ["/usr/local/bin/session-supervisor"]
