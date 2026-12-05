"""Entry point for the PyInstaller-packaged engine.

Keeping a real script (instead of pointing PyInstaller at ``-m``) makes the
frozen executable behave exactly like ``python -m clipforge.main``.
"""

from __future__ import annotations

import sys

from clipforge.main import main

if __name__ == "__main__":
    sys.exit(main())
