"""The engine-side meter (mac-medicao S1): off unless its key file exists at
boot, only fixed stage names and numbers, never in the way of a paste.
All data here is synthetic."""
import json
import threading
import types

import numpy as np
import pytest

from tests.test_ptt_order import ORDER, _StopLoop, _idle_session

BAIT = "ABACAXI-7731"


@pytest.fixture
def pasta(tmp_path, monkeypatch):
    monkeypatch.setenv("LARIS_MEDIR_DIR", str(tmp_path))
    return tmp_path


def _ligar(pasta):
    (pasta / "laris-medir-ligado").write_text("")


def _linhas(pasta):
    path = pasta / "laris-medicao.jsonl"
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines()]


class _Clock:
    def __init__(self):
        self.t = 1000.0

    def __call__(self):
        return self.t


def _run(monkeypatch, n=1, text="frase sintetica de teste", seconds=1.5, clock=None,
         mlx=None, typer_marks=True):
    """n PTT dictations through daemon.run with a fake engine whose fake
    steps leave the same marks the real hotkey, recorder and paste leave."""
    import laris.audio_capture as audio_mod
    import laris.daemon as daemon_mod
    import laris.medidor as medidor_mod
    import laris.platform as platform_mod

    clock = clock or _Clock()
    monkeypatch.setattr(medidor_mod, "_mono", clock)
    monkeypatch.setattr(medidor_mod, "_wall", lambda: clock.t + 5_000_000)
    if mlx is not None:
        monkeypatch.setattr(medidor_mod, "_ler_mlx", mlx)
    calls, typed = [], []

    class Overlay:
        def show(self, mode):
            calls.append(f"overlay.show:{mode}")
            if mode == "transcribing":
                clock.t += 0.005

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
            clock.t += 0.400
            return text

        def type_text(self, t):
            calls.append("type_text")
            typed.append(t)
            if typer_marks:
                clock.t += 0.002
                medidor_mod.marca("texto_ini")
                clock.t += 0.030
                medidor_mod.marca("texto_fim")
                clock.t += 0.004
                medidor_mod.marca("colar")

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
    waits = iter([("dictate", trigger.pressed)] * n)

    def fake_wait(pressed, hands_free=None, on_tick=lambda: None):
        try:
            return next(waits)
        except StopIteration:
            raise _StopLoop

    def fake_record_while(pressed, timeout_s=None, on_chunk=None):
        calls.append("record_while")
        clock.t += 1.0  # the key is held
        medidor_mod.marca("solta")
        clock.t += 0.010
        medidor_mod.marca("gravado")
        clock.t += 0.200
        medidor_mod.marca("ruido")
        return np.zeros(int(16000 * seconds), dtype=np.float32)

    monkeypatch.setattr(platform_mod, "get_backend", lambda: FakeBackend())
    monkeypatch.setattr(audio_mod, "record_while", fake_record_while)
    monkeypatch.setattr(daemon_mod, "_wait_for_ptt", fake_wait)
    # the daemon's own stt timer reads the same fake clock
    monkeypatch.setattr(daemon_mod, "time", types.SimpleNamespace(
        monotonic=lambda: clock.t, sleep=lambda s: None))

    with pytest.raises(_StopLoop):
        daemon_mod.run(make_voice_session=_idle_session, trigger=trigger)
    return calls, typed


# criterion 2
def test_without_the_key_file_the_path_is_unchanged_and_nothing_is_written_or_read(
        pasta, monkeypatch):
    def no_read():
        raise AssertionError("memory read while the meter is off")

    calls, typed = _run(monkeypatch, mlx=no_read)

    assert calls == ORDER
    assert typed == ["frase sintetica de teste"]
    assert list(pasta.iterdir()) == []


def test_marks_from_a_caller_that_never_started_the_meter_are_no_ops(pasta):
    """miris and the Linux tools call the recorder and the transcriber
    without daemon.run: the meter must stay off for them."""
    from laris import medidor

    _ligar(pasta)
    medidor.marca("solta")
    medidor.anotar_limite()
    medidor.fechar_ditado(1.0)

    assert [p.name for p in pasta.iterdir()] == ["laris-medir-ligado"]


# criterion 3
def test_with_the_key_file_the_engine_writes_a_header_first(pasta, monkeypatch):
    import os

    _ligar(pasta)
    _run(monkeypatch, n=0)
    header = _linhas(pasta)[0]

    assert header["tipo"] == "cabecalho"
    assert header["medidor"] == 1
    assert header["pid"] == os.getpid()
    assert set(header) >= {"python", "mlx", "mlx_whisper", "w"}


# criteria 1 (still), 4 and 5
def test_a_pasted_dictation_writes_one_line_of_stage_times(pasta, monkeypatch):
    _ligar(pasta)
    mlx = lambda: {"mlx_ativa": 300_000_000, "mlx_reserva": 50_000_000, "mlx_pico": 900_000_000}
    calls, _ = _run(monkeypatch, mlx=mlx)
    linha = _linhas(pasta)[1]

    assert calls == ORDER
    assert linha["tipo"] == "ditado"
    assert linha["captura"] == 10.0
    assert linha["ruido"] == 200.0
    assert linha["tela"] == 5.0
    assert linha["transcricao"] == 400.0
    assert linha["texto"] == 30.0
    assert linha["colar"] == 4.0
    assert linha["resto"] == 2.0
    assert linha["total"] == 651.0
    assert linha["audio_s"] == 1.5
    assert linha["limite"] == 0
    assert (linha["mlx_ativa"], linha["mlx_reserva"], linha["mlx_pico"]) == (
        300_000_000, 50_000_000, 900_000_000)
    assert linha["w_aperta"] < linha["w_solta"] < linha["w_stt"] < linha["w_colar"]


def test_stage_sums_equal_the_total_within_one_millisecond():
    import random

    from laris.medidor import ETAPAS, MARCAS, etapas

    rng = random.Random(7)
    for _ in range(500):
        t, marks = 50.0, {}
        for name in MARCAS:
            t += rng.random() * rng.choice([0.0001, 0.003, 0.5, 4.0])
            marks[name] = t
        e = etapas(marks)
        assert abs(sum(e[k] for k in ETAPAS) - e["total"]) <= 1.0


def test_no_line_when_nothing_was_pasted(pasta, monkeypatch):
    """A command-flow utterance or a failed paste never reaches Cmd+V."""
    _ligar(pasta)
    _run(monkeypatch, typer_marks=False)

    assert [linha["tipo"] for linha in _linhas(pasta)] == ["cabecalho"]


def test_a_recording_cut_at_the_limit_is_flagged(pasta, monkeypatch):
    """record_while stops at 30 s with the key still held."""
    from contextlib import contextmanager

    from laris import audio_capture, medidor

    _ligar(pasta)
    medidor.iniciar()
    medidor.inicio_ditado()
    pressed = threading.Event()
    pressed.set()

    @contextmanager
    def fake_stream(callback):
        callback(np.full((4, 1), 0.1, dtype=np.float32), 4, None, None)
        yield

    monkeypatch.setattr(audio_capture, "_open_stream", fake_stream)
    monkeypatch.setattr(audio_capture.config, "NOISE_REDUCTION", "off")
    audio_capture.record_while(pressed, timeout_s=0.01)

    assert medidor.atual()._limite == 1
    assert {"gravado", "ruido"} <= set(medidor.atual()._marcas)


# criterion 6
class _BrokenClock(_Clock):
    """The fake steps move .t; the meter's every read of it raises."""

    def __call__(self):
        raise OSError("clock")


@pytest.mark.parametrize("falha", ["memoria", "relogio", "arquivo"])
def test_a_failing_meter_never_costs_a_paste(pasta, monkeypatch, falha):
    _ligar(pasta)
    clock, mlx = _Clock(), None
    if falha == "memoria":
        def mlx():
            raise RuntimeError("mlx gone")
    elif falha == "relogio":
        clock = _BrokenClock()
    else:
        (pasta / "laris-medicao.jsonl").mkdir()  # every write fails

    calls, typed = _run(monkeypatch, n=2, clock=clock, mlx=mlx)

    assert typed == ["frase sintetica de teste"] * 2
    assert calls == ORDER * 2


# criterion 7
def test_the_dictated_text_never_reaches_the_measurement_file(pasta, monkeypatch):
    _ligar(pasta)
    _run(monkeypatch, n=3, text=BAIT)

    raw = (pasta / "laris-medicao.jsonl").read_text()
    assert raw.count(BAIT) == 0
    assert [linha["tipo"] for linha in _linhas(pasta)] == ["cabecalho"] + ["ditado"] * 3


# criterion 8
def test_the_push_to_talk_log_line_has_size_and_time_not_text(pasta, monkeypatch, capsys):
    _run(monkeypatch, text=BAIT)
    out = capsys.readouterr().out

    assert out.count(BAIT) == 0
    lines = [line for line in out.splitlines() if line.startswith("[Voice] dictate: ")]
    assert lines == ["[Voice] dictate: 12 caracteres (1.5s, stt=0.40s, amp=0.0000) -> phase=idle"]


def test_the_always_on_log_line_has_size_and_time_not_text(monkeypatch, capsys):
    import laris.audio_capture as audio_mod
    import laris.daemon as daemon_mod
    import laris.platform as platform_mod

    class Backend:
        def warm(self):
            pass

        def transcribe(self, audio, sample_rate):
            return BAIT

    class Vad:
        def stream_utterances(self):
            yield np.zeros(16000, dtype=np.float32), 16000

    monkeypatch.setattr(platform_mod, "get_backend", lambda: Backend())
    monkeypatch.setattr(audio_mod, "VadCapture", Vad)
    daemon_mod.run_always_on(make_voice_session=_idle_session)
    out = capsys.readouterr().out

    assert out.count(BAIT) == 0
    assert "[Voice] heard: 12 caracteres (audio=1.0s" in out


# criterion 18
def test_the_measurement_file_stops_growing_at_2000_lines(pasta):
    from laris.medidor import Medidor

    _ligar(pasta)  # the meter is on (criterion 18: WHILE it is on)
    path = pasta / "laris-medicao.jsonl"
    path.write_text("{}\n" * 1998)
    m = Medidor(path)
    m.cabecalho()
    for _ in range(5):
        m.inicio_ditado()
        for name in ("solta", "gravado", "ruido", "tela", "stt_ini", "stt_fim",
                     "texto_ini", "texto_fim", "colar"):
            m.marca(name)
        m.fechar_ditado(1.0)

    assert len(path.read_text().splitlines()) == 2000


# the real steps leave their marks
def test_releasing_the_held_key_marks_solta(monkeypatch):
    from laris import medidor
    from tests.test_hotkey import _make_ptt

    seen = []
    monkeypatch.setattr(medidor, "marca", seen.append)
    ptt, key, clock = _make_ptt(monkeypatch)
    import laris.hotkey as hotkey_mod
    monkeypatch.setattr(hotkey_mod.medidor, "marca", seen.append)

    ptt._on_press(key)
    clock.t += 1.0
    ptt._on_release(key)
    ptt._on_release(key)  # a second release with nothing held marks nothing

    assert seen == ["solta"]


def test_the_paste_marks_clipboard_and_cmd_v(monkeypatch):
    from types import SimpleNamespace

    from laris import dictation

    events = []
    monkeypatch.setattr(dictation.medidor, "marca", events.append)

    def fake_run(argv, **kwargs):
        events.append(argv[0])
        return SimpleNamespace(returncode=0, stdout=b"old")

    monkeypatch.setattr(dictation.subprocess, "run", fake_run)
    monkeypatch.setattr(dictation.time, "sleep", lambda _s: None)
    monkeypatch.setattr(dictation, "_paste_via_keyboard", lambda: events.append("PASTE"))
    monkeypatch.setattr("laris.app_context.format_for_focus", lambda text: text)

    dictation.type_text("ola")

    assert events == ["texto_ini", "pbpaste", "pbcopy", "texto_fim", "PASTE", "colar", "pbcopy"]


def test_a_failed_paste_never_marks_cmd_v(monkeypatch):
    from types import SimpleNamespace

    from laris import dictation

    events = []
    monkeypatch.setattr(dictation.medidor, "marca", events.append)
    monkeypatch.setattr(dictation.subprocess, "run",
                        lambda argv, **kw: SimpleNamespace(returncode=0, stdout=b""))

    def boom():
        raise RuntimeError("no grant")

    monkeypatch.setattr(dictation, "_paste_via_keyboard", boom)
    monkeypatch.setattr("laris.app_context.format_for_focus", lambda text: text)

    dictation.type_text("ola")

    assert "colar" not in events


# fix pass F2: `medir foto` removes the key file while Voxis is still open
def test_once_the_key_file_is_removed_the_open_engine_writes_nothing_more(
        pasta, monkeypatch):
    _ligar(pasta)
    _run(monkeypatch, n=1)
    assert [l["tipo"] for l in _linhas(pasta)] == ["cabecalho", "ditado"]

    (pasta / "laris-medir-ligado").unlink()
    (pasta / "laris-medicao.jsonl").unlink()
    import laris.medidor as medidor_mod
    from laris import medidor

    clock = _Clock()
    monkeypatch.setattr(medidor_mod, "_mono", clock)
    medidor.inicio_ditado()
    for m in medidor.MARCAS:
        clock.t += 0.01
        medidor.marca(m)
    medidor.fechar_ditado(1.5)

    assert list(pasta.iterdir()) == []
