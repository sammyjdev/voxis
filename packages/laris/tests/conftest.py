"""Suite-wide fixtures for laris."""
import os

import pytest

# Tests must never read the developer's real laris-settings.json - laris.config
# resolves overrides at import time, so this has to run before any laris import.
os.environ["LARIS_SETTINGS_PATH"] = "/nonexistent/laris-settings.json"
# nor turn the meter on from a real ~/.config/voice-at/laris-medir-ligado
os.environ["LARIS_MEDIR_DIR"] = "/nonexistent/voice-at"


@pytest.fixture(autouse=True)
def _meter_off_after_each_test():
    yield
    from laris import medidor
    medidor._atual = medidor._DESLIGADO
