.PHONY: build test package

build:
	mkdir -p bin
	CGO_ENABLED=0 go build -buildvcs=false -trimpath -ldflags="-s -w" -o bin/tmux-agents .

test:
	go test ./...

package: build
	mkdir -p dist
	tar -czf dist/tmux_agents-$$(go env GOOS)-$$(go env GOARCH).tar.gz agents.tmux bin/tmux-agents README.md
