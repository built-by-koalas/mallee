def pick_model(confirm=False):
    """Claude's session-only picker. Return the effective switch for the stand-in's log."""
    import os, termios, time, tty
    models = ["Opus", "Sonnet", "Haiku", *(f"claude-shop-{i}" for i in range(5)), "claude-shop-asks"]
    cursor = 0
    previous = termios.tcgetattr(0)
    try:
        tty.setraw(0)
        while True:
            rows = [f"{'❯' if i == cursor else ' '} {i+1}. {model}" for i, model in enumerate(models)]
            menu = "\r\n".join(rows)
            os.write(1, f"\033[2J\033[HSelect model\r\n{menu}\r\n↑/↓ to navigate · s to use this session only · enter to save · esc to cancel".encode())
            key = os.read(0, 8)
            if key == b"s": break
            cursor += {b"\033[B": 1, b"\033[A": -1}[key]
        model = models[cursor]
        if confirm:
            os.write(1, f"\033[2J\033[H──────────\r\n Switch model?\r\n\r\n Your next response will be slower.\r\n\r\n ❯ 1. Yes, switch to {model}\r\n   2. No, go back\r\n\r\n Enter to confirm · Esc to cancel".encode())
            assert os.read(0, 8) == b"1"
        if model != "claude-shop-asks":
            os.write(1, f"\033[2J\033[H❯ /model\r\n  ⎿  Set model to {model} for this session only\r\n".encode())
            time.sleep(.3)
        return "/model " + model.lower()
    finally:
        termios.tcsetattr(0, termios.TCSANOW, previous)
