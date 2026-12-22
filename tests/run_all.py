"""For the terminal suites: a part that fails is printed, and the next one runs."""
import functools
import traceback


def run_all(parts) -> bool:
    """Runs each part, printing any Exception without stopping, and returns whether all passed."""
    ok = True
    for part in parts:
        try:
            part()
        except Exception:
            ok = False
            name = getattr(part, "__name__", None)
            if not name and isinstance(part, functools.partial) and part.args:
                name = getattr(part.args[0], "__name__", None)
            print(f"FAIL  {name or repr(part)}\n{traceback.format_exc()}", end="", flush=True)
    return ok
