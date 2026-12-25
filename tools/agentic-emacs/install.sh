#!/usr/bin/env bash
# install.sh - install the packages of the agentic-emacs profile into its OWN elpa folder.
# Needs the network once (MELPA, GNU, NonGNU). Never touches ~/.config/emacs or ~/.emacs.d: HOME is the profile.
# usage: install.sh [STATE_DIR]     default STATE_DIR: $AEMACS_STATE, else $XDG_DATA_HOME/mxp/agentic-emacs/profile
# SPDX-License-Identifier: MIT
set -eu
here=$(cd "$(dirname "$0")" && pwd)
state=${1:-${AEMACS_STATE:-${XDG_DATA_HOME:-$HOME/.local/share}/mxp/agentic-emacs/profile}}
mkdir -p "$state/home" "$state/xdg/config" "$state/xdg/data" "$state/xdg/cache" "$state/xdg/state"
export HOME=$state/home XDG_CONFIG_HOME=$state/xdg/config XDG_DATA_HOME=$state/xdg/data
export XDG_CACHE_HOME=$state/xdg/cache XDG_STATE_HOME=$state/xdg/state
export AEMACS_STATE=$state
exec emacs --batch -q -l "$here/early-init.el" -l "$here/lisp/aemacs-install.el"
