# Contract: section 2 of CONTRACTS.md in Hale-Linux/core.
PREFIX ?= /usr
DESTDIR ?=
CARGO ?= cargo
# One file with these names; hard links, because haled reads the name of the file that asks.
PROGRAMS := hale-send hale-space hale-backup hale-first-steps
SHARE = $(DESTDIR)$(PREFIX)/share
UNITS = $(DESTDIR)$(PREFIX)/lib/systemd/user
# What the programs say with --version: the number in Cargo.toml never changes.
export HALE_VERSION ?= $(shell git describe --tags --always --dirty 2>/dev/null || echo 0.1)
# Days and times in the tests are those of this zone.
export TZ := Europe/Istanbul

.PHONY: build check test data install links clean

build:
	$(CARGO) build --release --locked
	mkdir -p build
	cp $(or $(CARGO_TARGET_DIR),target)/release/hale-apps build/
	data/icons/make.sh build/icons

check: data
	$(CARGO) fmt --check
	$(CARGO) clippy --locked --all-targets -- -D warnings
	$(CARGO) test --locked

test:
	$(CARGO) test --locked

# The files that belong to the programs; a tool that is not here is left out, and said so.
data:
	@if command -v desktop-file-validate >/dev/null; then desktop-file-validate data/applications/*.desktop; \
		else echo "left out: desktop-file-validate is not here"; fi
	@if command -v systemd-analyze >/dev/null; then tests/units.sh data/systemd; \
		else echo "left out: systemd-analyze is not here"; fi
	@data/icons/make.sh build/icons
	@for f in $$(find build/icons -name '*.svg'); do python3 -c 'import sys, xml.dom.minidom as m; m.parse(sys.argv[1])' $$f || exit 1; done

# Whether every app and address in the table of First steps is still there; needs the network.
links:
	python3 tests/links.py crates/steps/data/used.json

install:
	install -d $(DESTDIR)$(PREFIX)/bin
	install -m755 build/hale-apps $(DESTDIR)$(PREFIX)/bin/hale-send
	for name in $(filter-out hale-send,$(PROGRAMS)); do \
		ln -f $(DESTDIR)$(PREFIX)/bin/hale-send $(DESTDIR)$(PREFIX)/bin/$$name || exit 1; done
	install -d $(SHARE)/applications $(SHARE)/kio/servicemenus $(SHARE)/solid/actions $(UNITS)
	install -m644 data/applications/*.desktop $(SHARE)/applications/
	cp -r build/icons $(SHARE)/
	install -m755 data/servicemenus/*.desktop $(SHARE)/kio/servicemenus/
	install -m644 data/solid/*.desktop $(SHARE)/solid/actions/
	install -m644 data/systemd/* $(UNITS)/

clean:
	rm -rf build target
