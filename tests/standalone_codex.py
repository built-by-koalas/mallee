#!/usr/bin/env python3
"""The standalone viewer gets its model from the app-server on the named socket."""
import socket
import sys
import time

args = sys.argv[1:]
with socket.socket(socket.AF_UNIX) as sock:
    if args[:2] == ["app-server", "--listen"]:
        assert args[2].startswith("unix://")
        sock.bind(args[2][7:])
        sock.listen()
        with sock.accept()[0] as viewer:
            viewer.sendall(" ".join(args[3:]).encode())
        time.sleep(15)
    else:
        assert args[0] == "--remote" and args[1].startswith("unix://")
        sock.connect(args[1][7:])
        options = sock.makefile().read()
        if options:
            print(options, flush=True)
        else:
            print("  Which colour?\n\n› 1. Red\n  2. Blue\n\n  Press enter to confirm or esc to cancel", flush=True)
        time.sleep(15)
