PREFIX ?= $(HOME)/.local
BINDIR ?= $(PREFIX)/bin
ICONTHEME = $(PREFIX)/share/icons/hicolor
ICONDIR = $(ICONTHEME)/256x256/apps
DESKTOPDIR = $(PREFIX)/share/applications
CARGO_TARGET_DIR ?= target

EXEEXT_Windows_NT = .exe
BINARY = ai-term$(EXEEXT_$(OS))
RELEASE_BINARY = $(CARGO_TARGET_DIR)/release/$(BINARY)

all: build

release: build

build:
	cargo build --release --locked

install: build
	mkdir -p "$(DESTDIR)$(BINDIR)" "$(DESTDIR)$(ICONDIR)"
	install -m 0755 "$(RELEASE_BINARY)" "$(DESTDIR)$(BINDIR)/$(BINARY)"
	install -m 0644 assets/ai-term.png "$(DESTDIR)$(ICONDIR)/ai-term.png"
ifeq ($(shell uname -s),Linux)
	mkdir -p "$(DESTDIR)$(DESKTOPDIR)"
	install -m 0644 assets/ai-term.desktop "$(DESTDIR)$(DESKTOPDIR)/ai-term.desktop"
	if [ ! -f "$(DESTDIR)$(ICONTHEME)/index.theme" ] && [ -f /usr/share/icons/hicolor/index.theme ]; then \
		install -m 0644 /usr/share/icons/hicolor/index.theme "$(DESTDIR)$(ICONTHEME)/index.theme"; \
	fi
endif
ifeq ($(DESTDIR),)
	-gtk-update-icon-cache -q "$(ICONTHEME)" >/dev/null 2>&1
	-update-desktop-database -q "$(DESKTOPDIR)" >/dev/null 2>&1
endif

uninstall:
	rm -f "$(DESTDIR)$(BINDIR)/$(BINARY)" "$(DESTDIR)$(ICONDIR)/ai-term.png"
ifeq ($(shell uname -s),Linux)
	rm -f "$(DESTDIR)$(DESKTOPDIR)/ai-term.desktop"
endif

clean:
	cargo clean

test:
	cargo test --locked

.PHONY: all build release install uninstall clean test
