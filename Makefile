# A Mac with Homebrew can start here before just is installed. Keep the
# platform logic and validation in the same recipes that Studio uses.
apple := ios iphone ipad tvos
quest := quest quest-viewer
devices := $(apple) $(quest) xbox
targets := doctor quest-check $(devices) $(addsuffix -setup,$(apple) $(quest)) \
           $(addsuffix -install,$(devices)) $(addsuffix -run,$(devices)) \
           $(addsuffix -debug,$(devices)) $(addsuffix -data,$(apple) quest) \
           $(addsuffix -reload,$(apple) xbox) $(addsuffix -kit,$(quest)) xbox-deploy
options := device ip maps module iso mappack halo1 halo3 screen team keys
# Refuse typos (particularly device= or ip=) before a recipe can select
# a default destination. Toolchain settings can still come from the environment.
supplied := $(foreach key,$(.VARIABLES),$(if $(filter command,$(origin $(key))),$(key)))
unknown := $(filter-out $(options) H2_% ANDROID_% DEVELOPER_DIR,$(supplied))
ifneq ($(strip $(unknown)),)
$(error Unknown device option $(unknown))
endif

.PHONY: help $(targets)
help:
	@echo 'Try make ios-setup, make tvos-install, make quest-install or make xbox. Run just for all recipes.'

# Make exports command-line variables. Expand their values in double quotes
# in the shell so spaces and punctuation stay inside a single argument.
$(targets):
	@command -v just >/dev/null || brew install just
	@just $@ $(foreach key,$(filter $(options),$(supplied)),"$(key)=$${$(key)}")
