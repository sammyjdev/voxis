"""The push-to-talk dictation path, end to end with a fake engine: the order
of its calls is pinned before the meter touches it (mac-medicao, criteria 1
and 2), so a timing mark can never reorder or drop a step."""
import threading

import numpy as np
import pytest


class _StopLoop(Exception):
    pass


ORDER = [
    "overlay.show:dictate",
    "ducker.duck",
    "record_while",
    "overlay.show:transcribing",
    "transcribe",
    "type_text",
    "ducker.restore",
    "overlay.hide",
]


def run_one_dictation(monkeypatch, text="frase sintetica de teste", seconds=1.5,
                      after_type=None):
    """One PTT utterance through daemon.run; returns the calls in order and
    what reached type_text."""
    import laris.audio_capture as audio_mod
    import laris.daemon as daemon_mod
    import laris.platform as platform_mod

    calls: list[str] = []
    typed: list[str] = []

    class Overlay:
        def show(self, mode):
            calls.append(f"overlay.show:{mode}")

        def hide(self):
            calls.append("overlay.hide")

    class Ducker:
        def duck(self):
            calls.append("ducker.duck")

        def restore(self):
            calls.append("ducker.restore")

    class FakeBackend:
        def warm(self):
            pass

        def transcribe(self, audio, sample_rate):
            calls.append("transcribe")
            return text

        def type_text(self, t):
            calls.append("type_text")
            typed.append(t)
            if after_type is not None:
                after_type()

        def make_overlay(self, url):
            return Overlay()

        def make_ducker(self):
            return Ducker()

    class Trigger:
        label, stop_hint = "fake", "fake"

        def __init__(self):
            self.pressed = threading.Event()
            self.hands_free = threading.Event()

        def start(self):
            pass

    trigger = Trigger()
    waits = iter([("dictate", trigger.pressed)])

    def fake_wait(pressed, hands_free=None, on_tick=lambda: None):
        try:
            return next(waits)
        except StopIteration:
            raise _StopLoop

    def fake_record_while(pressed, timeout_s=None, on_chunk=None):
        calls.append("record_while")
        return np.zeros(int(16000 * seconds), dtype=np.float32)

    monkeypatch.setattr(platform_mod, "get_backend", lambda: FakeBackend())
    monkeypatch.setattr(audio_mod, "record_while", fake_record_while)
    monkeypatch.setattr(daemon_mod, "_wait_for_ptt", fake_wait)

    with pytest.raises(_StopLoop):
        daemon_mod.run(make_voice_session=lambda: _idle_session(), trigger=trigger)
    return calls, typed


def _idle_session():
    from unittest.mock import MagicMock

    from laris.state_machine import VoiceSession

    return VoiceSession(
        get_sessions=lambda: [],
        send_text=MagicMock(),
        send_enter=MagicMock(),
        end_session=MagicMock(),
    )


def test_a_push_to_talk_dictation_calls_its_steps_in_this_order(monkeypatch):
    calls, typed = run_one_dictation(monkeypatch)

    assert calls == ORDER
    assert typed == ["frase sintetica de teste"]
