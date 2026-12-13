# On a Mac with Homebrew, start from make even before just is installed.
# Keep all build logic and argument handling in the root justfile.
.PHONY: help doctor quest-setup quest quest-kit quest-install quest-run quest-debug quest-data quest-viewer quest-viewer-kit quest-viewer-install quest-viewer-run quest-viewer-debug
help:
	@echo 'Use make quest-install or make quest-viewer-install. Run just for all targets.'

doctor quest-setup quest quest-kit quest-install quest-run quest-debug quest-data quest-viewer quest-viewer-kit quest-viewer-install quest-viewer-run quest-viewer-debug:
	@command -v just >/dev/null || brew install just
	@just $@
