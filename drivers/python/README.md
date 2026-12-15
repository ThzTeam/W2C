# W2C Python driver

Expose Python functions to a web UI through the W2C bridge. Needs Python 3.8+ and nothing else (standard library only).

## Use

```python
import w2c

@w2c.expose
def greet(name):
    return f"Hello, {name}!"

if __name__ == "__main__":
    w2c.run()
```

From the page:

```js
const message = await w2c.call("greet", "Ana");
```

Other helpers:

- `@w2c.expose("other_name")` exposes a function under a custom name. `async def` functions work too.
- `w2c.emit("event", data)` pushes an event to every connected page, from any thread.
- `print()` is redirected to stderr, because stdout carries the protocol.

## Install

Copy `w2c.py` next to your script, or install it inside a virtual environment:

```sh
pip install ./drivers/python
```

## Try it

From the repository root:

```sh
w2c run --web examples/hello/web -- python3 examples/hello/main.py
```
