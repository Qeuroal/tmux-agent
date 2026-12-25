CARGO ?= cargo
PREFIX ?= $(HOME)/.local
export CARGO_TARGET_DIR := $(CURDIR)/target

.PHONY: build install test live
build:
	$(CARGO) build --release --locked
	mkdir -p bin
	cp target/release/tmux-agent bin/tmux-agents.tmp && mv bin/tmux-agents.tmp bin/tmux-agents

install: build
	mkdir -p "$(PREFIX)/bin"
	install -m 755 bin/tmux-agents "$(PREFIX)/bin/tmux-agent.new"
	mv "$(PREFIX)/bin/tmux-agent.new" "$(PREFIX)/bin/tmux-agent"

test:
	bash tests/launcher.sh
	$(CARGO) test --locked

live:
	$(CARGO) test --locked --test live -- --ignored --nocapture
