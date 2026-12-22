#!/usr/bin/python3 -I
"""The shell of every command a session runs: bash, confined once more. claude itself must write its own files under
~/.claude (login, session logs); a command has no business there."""

import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import confine

confine.apply(json.loads((HERE / "shim.json").read_text())["shell_folders"], network=False)
os.execv("/bin/bash", ["bash", *sys.argv[1:]])
