"""Stage timer for one push-to-talk dictation, off by default (mac-medicao S1).

It turns on only when ~/.config/voice-at/laris-medir-ligado exists as the
engine boots; `python -m laris medir` creates that file and `medir foto`
removes it. When on, each pasted dictation appends one JSON line of fixed
stage names and numbers to laris-medicao.jsonl - never the dictated text.

Every public function swallows its own errors: a broken meter must never cost
a paste. Durations use the monotonic clock inside this one process; the wall
clock (the w_* fields) only lets the command place its memory samples."""
from __future__ import annotations

import json
import os
import platform
import time
from pathlib import Path

FLAG_NAME = "laris-medir-ligado"
FILE_NAME = "laris-medicao.jsonl"
MAX_LINES = 2000

# the marks, in the order one dictation leaves them
MARCAS = ("solta", "gravado", "ruido", "tela", "stt_ini", "stt_fim",
          "texto_ini", "texto_fim", "colar")
# stage = (from mark, to mark); resto is whatever lies between the stages
_INTERVALOS = {
    "captura": ("solta", "gravado"),
    "ruido": ("gravado", "ruido"),
    "tela": ("ruido", "tela"),
    "transcricao": ("stt_ini", "stt_fim"),
    "texto": ("texto_ini", "texto_fim"),
    "colar": ("texto_fim", "colar"),
}
ETAPAS = (*_INTERVALOS, "resto")

_mono = time.monotonic
_wall = time.time


def config_dir() -> Path:
    return Path(os.environ.get("LARIS_MEDIR_DIR", "~/.config/voice-at")).expanduser()


def _ler_mlx() -> dict[str, int | None]:
    import mlx.core as mx

    return {"mlx_ativa": int(mx.get_active_memory()),
            "mlx_reserva": int(mx.get_cache_memory()),
            "mlx_pico": int(mx.get_peak_memory())}


def _versao(dist: str) -> str:
    try:
        from importlib.metadata import version
        return version(dist)
    except Exception:  # noqa: BLE001 - not installed (Linux) reads as nao_lido
        return "nao_lido"


def etapas(marcas: dict[str, float]) -> dict[str, float]:
    """Stage times in ms at 0.1 ms; their sum is the total within 1 ms."""
    ms = {name: (marcas[b] - marcas[a]) * 1000 for name, (a, b) in _INTERVALOS.items()}
    total = (marcas["colar"] - marcas["solta"]) * 1000
    ms["resto"] = total - sum(ms.values())
    out = {name: round(v, 1) for name, v in ms.items()}
    out["total"] = round(total, 1)
    return out


class _Desligado:
    """The meter when the key file was absent at boot: does nothing."""

    def cabecalho(self):
        pass

    def inicio_ditado(self):
        pass

    def marca(self, nome):
        pass

    def anotar_limite(self):
        pass

    def fechar_ditado(self, audio_s):
        pass

    def descartar(self):
        pass


class Medidor:
    def __init__(self, path: Path) -> None:
        self._path = path
        self._marcas: dict[str, float] = {}
        self._parede: dict[str, float] = {}
        self._limite = 0
        try:
            with path.open(encoding="utf-8") as f:
                self._linhas = sum(1 for _ in f)
        except OSError:
            self._linhas = 0

    def _escrever(self, linha: dict) -> None:
        if self._linhas >= MAX_LINES:
            return
        # `medir foto` removes the key file while Voxis is still open: from
        # then on nothing is written, so the file is never made again
        if not (self._path.parent / FLAG_NAME).exists():
            return
        with self._path.open("a", encoding="utf-8") as f:
            f.write(json.dumps(linha) + "\n")
        self._linhas += 1

    def cabecalho(self) -> None:
        self._escrever({
            "tipo": "cabecalho", "medidor": 1, "pid": os.getpid(),
            "python": platform.python_version(),
            "mlx": _versao("mlx"), "mlx_whisper": _versao("mlx-whisper"),
            "w": _wall(),
        })

    def inicio_ditado(self) -> None:
        self.descartar()
        self._parede["aperta"] = _wall()

    def marca(self, nome: str) -> None:
        self._marcas[nome] = _mono()
        if nome in ("solta", "stt_ini", "colar"):
            self._parede[nome] = _wall()

    def anotar_limite(self) -> None:
        self._limite = 1

    def descartar(self) -> None:
        self._marcas, self._parede, self._limite = {}, {}, 0

    def fechar_ditado(self, audio_s: float) -> None:
        marcas, parede, limite = self._marcas, self._parede, self._limite
        self.descartar()
        if any(m not in marcas for m in MARCAS) or "aperta" not in parede:
            return  # nothing was pasted (a command, an empty take, a failed paste)
        seq = [marcas[m] for m in MARCAS]
        if any(b < a for a, b in zip(seq, seq[1:])):
            return
        try:
            mlx = _ler_mlx()
        except Exception:  # noqa: BLE001 - no MLX or a failed read is nao_lido
            mlx = {"mlx_ativa": None, "mlx_reserva": None, "mlx_pico": None}
        self._escrever({
            "tipo": "ditado", **etapas(marcas),
            "audio_s": round(float(audio_s), 2), "limite": limite, **mlx,
            "w_aperta": parede["aperta"], "w_solta": parede["solta"],
            "w_stt": parede["stt_ini"], "w_colar": parede["colar"],
        })


_DESLIGADO = _Desligado()
_atual: _Desligado | Medidor = _DESLIGADO


def iniciar() -> None:
    """Called once by daemon.run when the engine is ready."""
    global _atual
    try:
        base = config_dir()
        if (base / FLAG_NAME).exists():
            _atual = Medidor(base / FILE_NAME)
            _atual.cabecalho()
        else:
            _atual = _DESLIGADO
    except Exception:  # noqa: BLE001
        pass


def atual():
    return _atual


def _seguro(nome: str, *args) -> None:
    try:
        getattr(_atual, nome)(*args)
    except Exception:  # noqa: BLE001 - the meter must never break dictation
        pass


def inicio_ditado() -> None:
    _seguro("inicio_ditado")


def marca(nome: str) -> None:
    _seguro("marca", nome)


def anotar_limite() -> None:
    _seguro("anotar_limite")


def fechar_ditado(audio_s: float) -> None:
    _seguro("fechar_ditado", audio_s)


def descartar() -> None:
    _seguro("descartar")
