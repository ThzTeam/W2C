"""W2C hello example: a few Python functions exposed to the web UI in ./web."""

import asyncio
import pathlib
import platform
import sys
import threading
import time

# Dev setup only: lets this example run straight from the repository.
# With `pip install ./drivers/python` this block is not needed.
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "drivers" / "python"))

import w2c  # noqa: E402


@w2c.expose
def greet(name: str) -> str:
    return f"Hello, {name}! Greetings from Python {platform.python_version()} on {platform.system()}."


@w2c.expose
def add(a: float, b: float) -> float:
    return a + b


@w2c.expose
def divide(a: float, b: float) -> float:
    # Raises ZeroDivisionError for b == 0: the web side gets a rejected promise.
    return a / b


@w2c.expose("system_info")
async def system_info() -> dict:
    # `async def` works too; the sleep stands in for slow I/O.
    await asyncio.sleep(0.3)
    return {
        "python": platform.python_version(),
        "system": platform.system(),
        "machine": platform.machine(),
    }


def tick_forever() -> None:
    while True:
        w2c.emit("tick", {"time": time.strftime("%H:%M:%S")})
        time.sleep(1)


if __name__ == "__main__":
    threading.Thread(target=tick_forever, daemon=True).start()
    w2c.run()
