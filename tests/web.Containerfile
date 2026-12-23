# Browsers for tests/web_*.py: Chromium, Firefox and WebKit with what each needs, tmux, and Playwright of the same version.
FROM mcr.microsoft.com/playwright:v1.66.1-noble
RUN apt-get update && apt-get install -y --no-install-recommends tmux git python3-pip locales \
 && pip install --break-system-packages playwright==1.66.1 mypy && rm -rf /var/lib/apt/lists/*
ENV LANG=C.UTF-8
