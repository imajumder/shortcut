"""Package entry point: ``python -m clipforge.main`` is launched by Tauri."""

import sys

from .main import main

if __name__ == "__main__":
    sys.exit(main())
