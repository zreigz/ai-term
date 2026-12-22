PREFIX ?= $(HOME)/.local
BINDIR ?= $(PREFIX)/bin
CARGO_TARGET_DIR ?= target

EXEEXT_Windows_NT = .exe
BINARY = ai-term$(EXEEXT_$(OS))
RELEASE_BINARY = $(CARGO_TARGET_DIR)/release/$(BINARY)

all: build

release: build

build:
	cargo build --release --locked

install: build
	mkdir -p "$(DESTDIR)$(BINDIR)"
	install -m 0755 "$(RELEASE_BINARY)" "$(DESTDIR)$(BINDIR)/$(BINARY)"

uninstall:
	rm -f "$(DESTDIR)$(BINDIR)/$(BINARY)"

clean:
	cargo clean

test:
	cargo test --locked

.PHONY: all build release install uninstall clean test
