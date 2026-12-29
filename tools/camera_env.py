"""Tiny dependency-free .env loader shared by this repo's Python tools.

Looks for a `.env` file at the repository root (one level up from this
file) and loads its KEY=VALUE lines into os.environ, without overwriting
anything already set in the real environment. See .env.example at the
repo root for the full list of variables and what they're for.
"""
import os

_REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
_ENV_FILE = os.path.join(_REPO_ROOT, ".env")
_loaded = False


def load() -> None:
    global _loaded
    if _loaded:
        return
    _loaded = True
    if not os.path.exists(_ENV_FILE):
        return
    with open(_ENV_FILE) as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            key, _, value = line.partition("=")
            key = key.strip()
            value = value.strip().strip('"').strip("'")
            os.environ.setdefault(key, value)


def require(name: str) -> str:
    load()
    value = os.environ.get(name)
    if not value:
        raise SystemExit(
            f"Missing {name}. Copy .env.example to .env at the repo root "
            f"and fill in your camera's real values."
        )
    return value


def get(name: str, default: str) -> str:
    load()
    return os.environ.get(name, default)
