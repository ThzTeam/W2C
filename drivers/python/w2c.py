"""W2C Python driver.

Exposes Python functions to a web UI through the W2C bridge (`w2c run`).

    import w2c

    @w2c.expose
    def greet(name):
        return f"Hello, {name}!"

    if __name__ == "__main__":
        w2c.run()

The bridge talks to this module with newline-delimited JSON on stdin/stdout.
`print()` is redirected to stderr once `run()` starts, so it can never corrupt
the protocol channel. Needs Python 3.8+ and nothing outside the standard library.
"""

from __future__ import annotations

import asyncio
import dataclasses
import datetime
import inspect
import json
import pathlib
import sys
import threading
import traceback
from concurrent.futures import ThreadPoolExecutor
from typing import Any, Callable, Dict, Optional

__version__ = "0.2.0"
__all__ = ["expose", "emit", "run"]

PROTOCOL_VERSION = 1
MAX_WORKERS = 16

_registry: Dict[str, Callable[..., Any]] = {}
_out = sys.stdout  # the real protocol channel, kept even after print() is redirected
_out_lock = threading.Lock()


def expose(arg: Any = None, *, name: Optional[str] = None) -> Any:
    """Make a function callable from the web UI.

    Usable as ``@expose``, ``@expose()``, ``@expose("js_name")`` or
    ``@expose(name="js_name")``. Both regular and ``async def`` functions work.
    """
    if callable(arg):
        return _register(arg, name)
    if isinstance(arg, str):
        name = arg
    return lambda func: _register(func, name)


def emit(event: str, data: Any = None) -> None:
    """Push an event to every connected web page (``w2c.on(event, cb)`` in JS).

    Safe to call from any thread.
    """
    _send({"type": "event", "event": event, "data": data})


def run() -> None:
    """Serve the exposed functions until the bridge closes stdin. Blocks."""
    global _out
    if sys.stdout is _out:
        sys.stdout = sys.stderr  # keep print() away from the protocol channel

    _send({"type": "ready", "protocol": PROTOCOL_VERSION, "methods": sorted(_registry)})

    try:
        with ThreadPoolExecutor(max_workers=MAX_WORKERS, thread_name_prefix="w2c") as pool:
            for line in iter(sys.stdin.readline, ""):
                line = line.strip()
                if not line:
                    continue
                try:
                    request = json.loads(line)
                except json.JSONDecodeError:
                    print(f"w2c: ignoring invalid JSON from bridge: {line!r}", file=sys.stderr)
                    continue
                pool.submit(_handle, request)
    except KeyboardInterrupt:
        pass


def _register(func: Callable[..., Any], name: Optional[str]) -> Callable[..., Any]:
    key = name or func.__name__
    if key in _registry:
        raise ValueError(f"w2c: a function named {key!r} is already exposed")
    _registry[key] = func
    return func


def _handle(request: Dict[str, Any]) -> None:
    call_id = request.get("id")
    try:
        result = _invoke(request)
        _send({"id": call_id, "result": result})
    except Exception as exc:  # report anything the function raises back to the caller
        traceback.print_exc()
        _send({"id": call_id, "error": {"type": type(exc).__name__, "message": str(exc)}})


def _invoke(request: Dict[str, Any]) -> Any:
    method = request.get("method")
    func = _registry.get(method)
    if func is None:
        raise LookupError(f"method not exposed: {method!r}")

    params = request.get("params") or []
    args, kwargs = ((), params) if isinstance(params, dict) else (params, {})

    if inspect.iscoroutinefunction(func):
        return asyncio.run(func(*args, **kwargs))
    return func(*args, **kwargs)


def _send(message: Dict[str, Any]) -> None:
    # Serialize first so a non-serializable result never leaves a half-written line.
    line = json.dumps(message, default=_json_default, separators=(",", ":"), allow_nan=False)
    with _out_lock:
        _out.write(line + "\n")
        _out.flush()


def _json_default(obj: Any) -> Any:
    if dataclasses.is_dataclass(obj) and not isinstance(obj, type):
        return dataclasses.asdict(obj)
    if isinstance(obj, (set, frozenset)):
        return sorted(obj, key=repr)
    if isinstance(obj, (datetime.datetime, datetime.date, datetime.time)):
        return obj.isoformat()
    if isinstance(obj, pathlib.PurePath):
        return str(obj)
    raise TypeError(f"Object of type {type(obj).__name__} is not JSON serializable")
