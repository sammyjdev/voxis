"""`python -m laris medir` (mac-medicao S1): guides the measurement, reads
memory, does the sums and applies the decision table. Every number here is
an invented example, never a measurement."""
import json
import re
import struct
from pathlib import Path
from unittest.mock import MagicMock

import pytest

BAIT = "ABACAXI-7731"
REPO = Path(__file__).resolve().parents[3]
MB = 1024 * 1024


# criterion 9: the phrases
def test_the_guide_has_one_warm_up_twenty_short_and_two_long_phrases():
    from laris import medir

    tsv = (REPO / "scripts/stt_bench/voice-phrases.tsv").read_text(encoding="utf-8")
    source = [line.split("\t")[0] for line in tsv.splitlines() if line.strip()]
    expected = [p.replace("Abre um pull request contra a master.",
                          "Quero abrir um pull request contra a master.") for p in source]

    assert medir.FRASES_CURTAS == expected
    assert len(medir.FRASES_CURTAS) == 20
    assert isinstance(medir.AQUECIMENTO, str) and medir.AQUECIMENTO
    assert len(medir.LONGAS) == 2
    for longa in medir.LONGAS:
        words = len(longa.split())
        assert 40 <= words <= 60  # about 20 s of speech, well under the 30 s cut
    assert len(medir.GUIA) == 23


def test_every_guided_phrase_is_pasted_and_none_is_a_command():
    from laris import medir
    from laris.daemon import route_utterance
    from laris.state_machine import PHASE_IDLE, VoiceSession

    panel = {name: MagicMock() for name in ("get_sessions", "send_text", "send_enter",
                                             "spawn_and_target", "end_session")}
    panel["get_sessions"].return_value = []
    session = VoiceSession(**panel)
    typer = MagicMock()

    for _label, frase in medir.GUIA:
        assert route_utterance(frase, session, typer) == PHASE_IDLE

    assert typer.call_count == 23
    for name, mock in panel.items():
        assert mock.call_count == 0, name


# criterion 12: memory fields from hand-built bytes
def _rusage_bytes(resident, footprint, lifetime_max):
    fields = [0] * 35
    fields[6], fields[7], fields[28] = resident, footprint, lifetime_max
    return b"\x11" * 16 + struct.pack("<35Q", *fields)


def test_rusage_v4_fields_are_read_at_their_offsets():
    from laris.medir import parse_rusage_v4

    got = parse_rusage_v4(_rusage_bytes(276 * MB, 300 * MB, 900 * MB))

    assert got == {"residente": 276 * MB, "footprint": 300 * MB, "pico": 900 * MB}


def test_a_short_or_missing_buffer_reads_as_nothing():
    from laris.medir import parse_rusage_v4

    assert parse_rusage_v4(None) is None
    assert parse_rusage_v4(b"\x00" * 100) is None


PS = """\
  101     1 02-01:00:00 /Applications/VOXIS.app/Contents/MacOS/voxis
  202   101    10:00 /opt/exemplo/voxis/packages/laris/.venv/bin/python -u -m laris
  303   202    09:58 /opt/exemplo/voxis/packages/laris/.venv/bin/python -m laris.overlay_app
  404     1    09:57 /System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent
  405     1 01:00:00 /System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.GPU.xpc/Contents/MacOS/com.apple.WebKit.GPU
  505   101    05:00 /opt/exemplo/voxis/packages/miris/.venv/bin/python -m miris
  606     1    00:10 /bin/zsh
"""


def test_the_voxis_processes_are_found_and_web_pages_only_after_the_engine():
    from laris.medir import classificar_processos, parse_ps

    procs = parse_ps(PS)
    got = classificar_processos(procs, motor_pid=202)

    assert got == {101: "tray", 202: "motor", 303: "orb", 404: "web_aprox", 505: "miris"}


def test_etime_is_read_in_seconds():
    from laris.medir import parse_etime

    assert parse_etime("09:58") == 598
    assert parse_etime("01:00:00") == 3600
    assert parse_etime("02-01:00:00") == 2 * 86400 + 3600


def test_swap_usage_is_read_in_megabytes():
    from laris.medir import parse_swap

    assert parse_swap("total = 2048.00M  used = 1024.50M  free = 1023.50M  (encrypted)") == 1024.5
    assert parse_swap("total = 4.00G  used = 1.50G  free = 2.50G") == 1536.0
    assert parse_swap("nada") is None


# criterion 13: samples are classified by the engine's instants
DITADO = {"w_aperta": 100.0, "w_solta": 102.0, "w_stt": 102.3, "w_colar": 103.0}


def test_samples_are_classified_by_the_engine_instants():
    from laris.medir import classificar_amostra

    ditados = [DITADO, {k: v + 10 for k, v in DITADO.items()}]

    assert classificar_amostra(99.9, ditados) == "parado_antes"
    assert classificar_amostra(100.0, ditados) == "gravando"
    assert classificar_amostra(101.9, ditados) == "gravando"
    assert classificar_amostra(102.5, ditados) == "transcrevendo"
    assert classificar_amostra(103.0, ditados) == "transcrevendo"
    assert classificar_amostra(105.0, ditados) == "parado_depois"
    assert classificar_amostra(111.0, ditados) == "gravando"
    assert classificar_amostra(200.0, ditados) == "parado_depois"


def test_nearest_rank_percentiles():
    from laris.medir import percentil

    vals = list(range(1, 21))  # 20 short dictations
    assert percentil(vals, 50) == 10
    assert percentil(vals, 90) == 18
    assert percentil([], 50) is None


# criterion 16: one test per rule and one at each limit
BASE = {
    "validos": 20, "total_parado_mb": 1000.0, "total_pico_mb": 1500.0,
    "mlx_reserva_mb": 10.0, "ruido_mem_mb": 10.0, "ruido_p50_ms": 10.0,
    "total_p50_ms": 1000.0, "parado_orb_mb": 10.0, "parado_web_aprox_mb": 0.0,
    "mlx_ativa_mb": 100.0, "texto_p50_ms": 20.0,
}


def _decide(**changes):
    from laris.medir import decide

    return decide({**BASE, **changes})


def test_r0_too_few_valid_dictations_or_footprint_unread():
    assert _decide(validos=19) == "R0"
    assert _decide(validos=20) == "R8"
    assert _decide(total_parado_mb="nao_lido") == "R0"
    assert _decide(total_pico_mb="nao_lido") == "R0"


def test_r1_low_memory_has_no_memory_fix():
    assert _decide(total_parado_mb=499.9, total_pico_mb=999.9, mlx_reserva_mb=400.0) == "R1"
    assert _decide(total_parado_mb=500.0, total_pico_mb=999.9) == "R8"
    # R1 is off at the peak limit; that peak is 2x the stopped total, so R5
    assert _decide(total_parado_mb=499.9, total_pico_mb=1000.0) == "R5"


def test_r1_keeps_the_time_rules():
    assert _decide(total_parado_mb=400.0, total_pico_mb=800.0, texto_p50_ms=100.0) == "R1+R6"
    assert _decide(total_parado_mb=400.0, total_pico_mb=800.0, ruido_p50_ms=150.0) == "R1+R3"


def test_r2_reserve_at_15_percent():
    assert _decide(mlx_reserva_mb=150.0) == "R2"
    assert _decide(mlx_reserva_mb=149.0) == "R8"


def test_r3_noise_cleanup_by_memory_or_by_time():
    assert _decide(ruido_mem_mb=150.0) == "R3"
    assert _decide(ruido_mem_mb=149.0) == "R8"
    assert _decide(ruido_p50_ms=150.0) == "R3"
    assert _decide(ruido_p50_ms=149.0) == "R8"


def test_r4_orb_and_its_web_pages():
    assert _decide(parado_orb_mb=100.0, parado_web_aprox_mb=50.0) == "R4"
    assert _decide(parado_orb_mb=100.0, parado_web_aprox_mb=49.0) == "R8"
    assert _decide(parado_orb_mb=100.0, parado_web_aprox_mb="nao_lido") == "R8"


def test_at_most_two_fixes_largest_first():
    got = _decide(mlx_reserva_mb=200.0, ruido_mem_mb=300.0, parado_orb_mb=250.0)
    assert got == "R3+R4"


def test_r5_model_or_peak_when_no_fix_opens():
    assert _decide(mlx_ativa_mb=500.0) == "R5"
    assert _decide(mlx_ativa_mb=499.0) == "R8"
    assert _decide(total_pico_mb=2000.0) == "R5"
    assert _decide(total_pico_mb=1999.0) == "R8"
    assert _decide(mlx_ativa_mb=500.0, mlx_reserva_mb=150.0) == "R2"


def test_r6_clipboard_time():
    assert _decide(texto_p50_ms=100.0) == "R6"
    assert _decide(texto_p50_ms=99.9) == "R8"


def test_r7_growth_by_the_end_of_the_day_not_explained_by_the_reserve():
    assert _decide(foto_total_mb=1300.0, foto_mlx_reserva_mb=10.0) == "R7"
    assert _decide(foto_total_mb=1299.0, foto_mlx_reserva_mb=10.0) == "R8"
    # 40% growth, 20 of it from the reserve: 20% unexplained is below 30%
    assert _decide(foto_total_mb=1400.0, foto_mlx_reserva_mb=210.0) == "R8"
    # 40% growth, 10 of it from the reserve: 30% unexplained is the limit
    assert _decide(foto_total_mb=1400.0, foto_mlx_reserva_mb=110.0) == "R7"


def test_r8_nothing_above():
    assert _decide() == "R8"


# criterion 14: the block
def test_the_block_holds_only_listed_fields_and_safe_values():
    from laris.medir import CAMPOS, formatar_bloco

    campos = {"medicao": "completa", "validos": 20, "python": "3.11.9",
              "total_parado_mb": 812.25, "decisao": "R2+R4",
              "mlx": "/Users/alguem/segredo", "mlx_whisper": BAIT,
              "campo_inventado": 1}
    bloco = formatar_bloco(campos).splitlines()

    assert bloco[0] == "INICIO" and bloco[-1] == "FIM"
    assert len(bloco) - 2 <= 60
    assert len(CAMPOS) <= 60
    body = dict(line.split("=", 1) for line in bloco[1:-1])
    assert list(body) == list(CAMPOS)
    assert body["medicao"] == "completa"
    assert body["validos"] == "20"
    assert body["python"] == "3.11.9"
    assert body["total_parado_mb"] == "812.2" or body["total_parado_mb"] == "812.3"
    assert body["decisao"] == "R2+R4"
    assert body["mlx"] == "nao_lido"
    assert body["mlx_whisper"] == "nao_lido"
    assert "campo_inventado" not in body
    value = re.compile(r"^(-?\d+(\.\d+)?|\d+(\.\d+){1,3}|nao_lido|completa|incompleta|foto"
                       r"|R[0-8](\+R[0-8])*)$")
    assert all(value.match(v) for v in body.values())


# the full guided run, with a fake engine and fake memory
class FakeWorld:
    """A fake clock, a fake engine that appends lines when a phrase is shown,
    and fake memory readings. Values are invented."""

    def __init__(self, pasta, write_header=True, dictate=True, text=BAIT):
        self.t = 5_000_000.0
        self.pasta = pasta
        self.write_header = write_header
        self.dictate = dictate
        self.text = text
        self.out: list[str] = []
        self.pending: float | None = None
        self.n = 0

    # clock
    def agora(self):
        return self.t

    def dormir(self, s):
        self.t += s
        path = self.pasta / "laris-medicao.jsonl"
        if self.write_header and self.t > 5_000_010 and not self._has_header():
            with path.open("a") as f:
                f.write(json.dumps({"tipo": "cabecalho", "medidor": 1, "pid": 202,
                                    "python": "3.11.9", "mlx": "0.33.0",
                                    "mlx_whisper": "0.4.3", "w": self.t}) + "\n")
        if self.pending is not None and self.t >= self.pending:
            self.pending = None
            self.n += 1
            w = self.t
            total = 600.0 + self.n
            line = {"tipo": "ditado", "captura": 20.0, "ruido": 100.0, "tela": 5.0,
                    "transcricao": 400.0, "texto": 40.0, "colar": 3.0,
                    "resto": total - 568.0, "total": total, "audio_s": 2.0, "limite": 0,
                    "mlx_ativa": 400 * MB, "mlx_reserva": 120 * MB, "mlx_pico": 900 * MB,
                    "w_aperta": w - 3.0, "w_solta": w - 1.0, "w_stt": w - 0.6, "w_colar": w}
            with path.open("a") as f:
                f.write(json.dumps(line) + "\n")

    def _has_header(self):
        path = self.pasta / "laris-medicao.jsonl"
        return path.exists() and "cabecalho" in path.read_text()

    def escrever(self, s=""):
        self.out.append(s)
        if self.dictate and s.startswith("Frase "):
            self.pending = self.t + 4.0

    def ler_amostra(self, motor_pid):
        from laris.medir import Amostra

        busy = self.pending is not None
        motor = (900 if busy else 700) * MB
        return Amostra(w=self.t, footprint={"tray": 50 * MB, "motor": motor,
                                            "orb": 40 * MB, "web_aprox": 30 * MB},
                       residente_motor=300 * MB, pico_motor=950 * MB)

    def ler_swap(self):
        return 12.5


def _medir(pasta, world, **kw):
    from laris import medir

    return medir.medir(pasta, agora=world.agora, dormir=world.dormir, escrever=world.escrever,
                       ler_amostra=world.ler_amostra, ler_swap=world.ler_swap, **kw)


def _block(out):
    text = "\n".join(out)
    start, end = text.index("INICIO"), text.index("FIM")
    return dict(line.split("=", 1) for line in text[start:end].splitlines()[1:] if line)


def test_the_guided_run_prints_a_block_that_names_the_rule(tmp_path):
    world = FakeWorld(tmp_path)
    code = _medir(tmp_path, world)
    block = _block(world.out)
    text = "\n".join(world.out)

    assert code == 0
    assert "Sair" in text  # asks to quit and reopen Voxis
    assert sum(1 for s in world.out if s.startswith("Frase ")) == 23
    assert block["medicao"] == "completa"
    assert block["validos"] == "20"
    assert block["total_parado_mb"] == "820.0"  # 50 + 700 + 40 + 30
    assert block["total_pico_mb"] == "1020.0"
    assert block["total_p50_ms"] == "611.0"
    assert block["total_p90_ms"] == "619.0"
    assert block["texto_p50_ms"] == "40.0"
    assert block["swap_antes_mb"] == "12.5"
    assert block["mlx_reserva_mb"] == "120.0"
    assert block["ruido_mem_mb"] == "200.0"  # 900 during the warm-up's cleanup - 700 before
    # reserve 120 of 820 is 14.6% (no R2), orb 70 of 820 is 8.5% (no R4),
    # noise cleanup 200 of 820 is 24% (R3)
    assert block["decisao"] == "R3"
    assert text.count(BAIT) == 0


def test_no_header_in_180_seconds_exits_2_without_numbers(tmp_path):
    world = FakeWorld(tmp_path, write_header=False)
    code = _medir(tmp_path, world)
    text = "\n".join(world.out)

    assert code == 2
    assert "o Voxis abriu de outra pasta ou não abriu" in text
    assert "INICIO" not in text
    assert not re.search(r"\d+\.\d", text)


def test_thirty_minutes_without_dictating_prints_an_incomplete_block(tmp_path):
    world = FakeWorld(tmp_path, dictate=False)
    code = _medir(tmp_path, world)
    block = _block(world.out)

    assert code == 1
    assert block["medicao"] == "incompleta"
    assert block["decisao"] == "R0"


def test_ctrl_c_prints_an_incomplete_block(tmp_path):
    world = FakeWorld(tmp_path)
    calls = {"n": 0}
    sleep = world.dormir

    def interrupted(s):
        calls["n"] += 1
        if calls["n"] == 400:
            raise KeyboardInterrupt
        sleep(s)

    world.dormir = interrupted
    code = _medir(tmp_path, world)

    assert code == 1
    assert _block(world.out)["medicao"] == "incompleta"


def test_the_run_never_reads_the_keyboard(tmp_path, monkeypatch):
    import builtins

    def no_input(*a, **k):
        raise AssertionError("medir read the keyboard")

    monkeypatch.setattr(builtins, "input", no_input)
    monkeypatch.setattr("sys.stdin", None)
    assert _medir(tmp_path, FakeWorld(tmp_path)) == 0


# criterion 10
def test_the_command_opens_no_microphone_no_sudo_and_no_network(tmp_path, monkeypatch):
    import socket
    import subprocess

    from laris import medir

    source = Path(medir.__file__).read_text(encoding="utf-8")
    for forbidden in ("sounddevice", "import socket", "urllib", "http.client",
                      "requests", "sudo", "audio_capture"):
        assert forbidden not in source, forbidden

    argvs = []
    monkeypatch.setattr(subprocess, "run", lambda argv, **kw: argvs.append(argv) or
                        MagicMock(returncode=0, stdout="total = 1.00M  used = 0.50M  free = 0.50M"))

    def no_connect(*a, **k):
        raise AssertionError("network")

    monkeypatch.setattr(socket.socket, "connect", no_connect)
    medir.ler_processos()
    medir.ler_swap()

    assert [a[0] for a in argvs] == ["ps", "sysctl"]


# criterion 17
def test_the_end_of_day_photo_compares_and_removes_both_files(tmp_path):
    world = FakeWorld(tmp_path)
    assert _medir(tmp_path, world) == 0

    from laris import medir

    world.out.clear()
    code = medir.foto(tmp_path, agora=world.agora, dormir=world.dormir,
                      escrever=world.escrever, ler_amostra=world.ler_amostra,
                      ler_swap=world.ler_swap)
    block = _block(world.out)

    assert code == 0
    assert block["medicao"] == "foto"
    assert block["foto_total_mb"] == "820.0"
    assert block["comparacao"] == "0.0"
    assert block["decisao"] == "R3"
    assert list(tmp_path.iterdir()) == []


def test_a_photo_without_a_stored_measurement_says_so(tmp_path):
    world = FakeWorld(tmp_path)
    from laris import medir

    code = medir.foto(tmp_path, agora=world.agora, dormir=world.dormir,
                      escrever=world.escrever, ler_amostra=world.ler_amostra,
                      ler_swap=world.ler_swap)
    block = _block(world.out)

    assert code == 0
    assert block["comparacao"] == "nao_lido"


# criterion 7, the command's side
def test_the_bait_never_reaches_the_command_output(tmp_path):
    world = FakeWorld(tmp_path, text=BAIT)
    _medir(tmp_path, world)

    assert "\n".join(world.out).count(BAIT) == 0


def test_medir_is_a_subcommand_of_python_m_laris(monkeypatch):
    import laris.__main__ as main_mod
    from laris import medir

    seen = []
    monkeypatch.setattr(medir, "main", lambda argv: seen.append(argv) or 0)

    with pytest.raises(SystemExit) as exc:
        main_mod.main(["medir"])
    assert exc.value.code == 0
    with pytest.raises(SystemExit):
        main_mod.main(["medir", "foto"])

    assert seen == [[], ["foto"]]


# fix pass F1: an unfinished run leaves the meter on until `medir foto`
def test_an_unfinished_run_says_how_to_switch_the_meter_off(tmp_path):
    world = FakeWorld(tmp_path, dictate=False)
    assert _medir(tmp_path, world) == 1
    text = "\n".join(world.out)
    after = text[text.index("FIM"):]

    assert ".venv/bin/python -m laris medir foto" in after

    from laris import medir

    medir.foto(tmp_path, agora=world.agora, dormir=world.dormir, escrever=world.escrever,
               ler_amostra=world.ler_amostra, ler_swap=world.ler_swap)
    assert list(tmp_path.iterdir()) == []


# fix pass F3: `git switch -` follows the reflog, not the branch Sammy came from
def test_no_message_sends_back_with_git_switch_dash(tmp_path):
    runs = []
    for world in (FakeWorld(tmp_path), FakeWorld(tmp_path, write_header=False)):
        _medir(tmp_path, world)
        runs.append("\n".join(world.out))
    from laris import medir

    world = FakeWorld(tmp_path)
    medir.foto(tmp_path, agora=world.agora, dormir=world.dormir, escrever=world.escrever,
               ler_amostra=world.ler_amostra, ler_swap=world.ler_swap)
    runs.append("\n".join(world.out))

    for text in runs:
        assert "git switch -" not in text
    assert "o ramo que você anotou no passo 1" in runs[1]
    assert "o ramo que você anotou no passo 1" in runs[2]


# fix pass F4: other apps' web pages would count as the orb's
def test_the_guide_asks_to_close_safari_and_mail(tmp_path):
    world = FakeWorld(tmp_path)
    _medir(tmp_path, world)
    text = "\n".join(world.out)

    assert "Safari" in text and "Mail" in text
    assert text.index("Safari") < text.index("Frase 1 ")
