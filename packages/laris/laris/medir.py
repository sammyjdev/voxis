"""`python -m laris medir` and `python -m laris medir foto` (mac-medicao S1).

The command only watches the Voxis the user opened the normal way (AD-003):
it turns the engine's stage timer on with a key file, asks for a restart,
reads the memory of every Voxis process 5 times a second, shows the phrases
to dictate, and prints one block of numbers between INICIO and FIM that
already names the rule of the decision table.

It never opens the microphone, never reads the keyboard, never calls the
network and needs no admin rights: memory comes from `ps`, `sysctl` and the
kernel's per-process usage call for processes of the same user. A value it
could not read is printed as nao_lido, never as 0."""
from __future__ import annotations

import json
import os
import re
import statistics
import struct
import subprocess
import sys
import time
from dataclasses import dataclass, field
from math import ceil
from pathlib import Path
from typing import Callable

from laris import medidor

MB = 1024 * 1024
TICK_S = 0.2
CABECALHO_S = 180
PARADO_ANTES_S = 60
PARADO_DEPOIS_S = 90
JANELA_PARADO_S = 30
FOTO_S = 10
LIMITE_S = 30 * 60

# the 20 phrases of scripts/stt_bench/voice-phrases.tsv, with one change:
# "Abre ..." at the start is a voice command, so nothing would be pasted
FRASES_CURTAS = [
    "Roda o pytest no laris e me mostra só as falhas.",
    "Faz o commit e não dá push ainda.",
    "Quero abrir um pull request contra a master.",
    "O tray do VOXIS não mudou o ícone para vermelho.",
    "Testa o hands-free com o Super C.",
    "Qual a latência do faster-whisper na GPU?",
    "Troca o modelo para o large-v3-turbo.",
    "O PipeWire não achou o sink padrão.",
    "Baixa o volume para quarenta por cento com o wpctl.",
    "Revisa o diff com o Codex em high effort.",
    "Cria um endpoint REST em Spring Boot que retorna JSON.",
    "O consumer do Kafka está com lag de dois mil e quinhentos eventos.",
    "Atualiza o README e o BACKLOG.",
    "Isso não funcionou.",
    "Pode seguir.",
    "Reverte o último commit.",
    "Quantos testes passaram no cargo test?",
    "Instala o DeepFilterNet no venv do laris.",
    "A reunião com o cliente ficou para quinta às três da tarde.",
    "Manda o resumo da reunião para o vault no Obsidian.",
]
AQUECIMENTO = "Bom dia, este é um teste de aquecimento do ditado."
# about 20 s of speech each, well under the 30 s cut
LONGAS = [" ".join(FRASES_CURTAS[0:6]), " ".join(FRASES_CURTAS[9:16])]
GUIA = ([("aquecimento", AQUECIMENTO)]
        + [(f"curta {i}", f) for i, f in enumerate(FRASES_CURTAS, 1)]
        + [(f"longa {i}", f) for i, f in enumerate(LONGAS, 1)])

PAPEIS = ("tray", "motor", "orb", "web_aprox", "miris")


# ---------------------------------------------------------------- reading


def parse_rusage_v4(buf: bytes | None) -> dict[str, int] | None:
    """rusage_info_v4: a 16-byte uuid, then uint64 fields. Resident is field
    6, footprint 7 and lifetime peak footprint 28."""
    if buf is None or len(buf) < 16 + 35 * 8:
        return None
    f = struct.unpack_from("<35Q", buf, 16)
    return {"residente": f[6], "footprint": f[7], "pico": f[28]}


def _proc_pid_rusage(pid: int) -> bytes | None:
    if sys.platform != "darwin":
        return None
    try:
        import ctypes

        lib = ctypes.CDLL("/usr/lib/libproc.dylib")
        buf = ctypes.create_string_buffer(16 + 35 * 8)
        if lib.proc_pid_rusage(int(pid), 4, buf) != 0:  # 4 = RUSAGE_INFO_V4
            return None
        return buf.raw
    except Exception:  # noqa: BLE001 - unreadable is nao_lido
        return None


@dataclass
class Proc:
    pid: int
    ppid: int
    etime: int
    command: str


def parse_etime(s: str) -> int:
    """ps etime: [[dd-]hh:]mm:ss, in seconds."""
    dias, _, resto = s.rpartition("-")
    partes = [int(p) for p in resto.split(":")]
    while len(partes) < 3:
        partes.insert(0, 0)
    h, m, sec = partes
    return (int(dias) if dias else 0) * 86400 + h * 3600 + m * 60 + sec


def parse_ps(text: str) -> list[Proc]:
    procs = []
    for line in text.splitlines():
        parts = line.split(None, 3)
        if len(parts) < 4:
            continue
        try:
            procs.append(Proc(int(parts[0]), int(parts[1]), parse_etime(parts[2]), parts[3]))
        except ValueError:
            continue
    return procs


def _e_motor(cmd: str) -> bool:
    return bool(re.search(r"-m laris(\s|$)", cmd)) and "medir" not in cmd


def classificar_processos(procs: list[Proc], motor_pid: int | None) -> dict[int, str]:
    """pid -> role. Web pages are the system's WebKit processes started after
    the engine (an approximation, so the field is marked aprox)."""
    por_pid = {p.pid: p for p in procs}
    if motor_pid is None:
        candidatos = [p for p in procs if _e_motor(p.command) and "overlay_app" not in p.command
                      and p.pid != os.getpid()]
        motor_pid = candidatos[0].pid if candidatos else None
    motor = por_pid.get(motor_pid) if motor_pid is not None else None
    if motor is None:
        return {}
    papeis = {motor.pid: "motor"}
    if motor.ppid in por_pid and motor.ppid != 1:
        papeis[motor.ppid] = "tray"
    for p in procs:
        if p.pid in papeis:
            continue
        if p.ppid == motor.pid and "laris.overlay_app" in p.command:
            papeis[p.pid] = "orb"
        elif "com.apple.WebKit" in p.command and p.etime <= motor.etime:
            papeis[p.pid] = "web_aprox"
        elif re.search(r"-m miris(\s|$)", p.command):
            papeis[p.pid] = "miris"
    return papeis


def ler_processos() -> list[Proc]:
    try:
        out = subprocess.run(["ps", "-x", "-o", "pid=,ppid=,etime=,command="],
                             capture_output=True, text=True, timeout=5)
        return parse_ps(out.stdout or "")
    except Exception:  # noqa: BLE001
        return []


def parse_swap(text: str) -> float | None:
    m = re.search(r"used\s*=\s*([\d.]+)([MG])", text or "")
    if not m:
        return None
    valor = float(m.group(1))
    return valor * 1024 if m.group(2) == "G" else valor


def ler_swap() -> float | None:
    try:
        out = subprocess.run(["sysctl", "-n", "vm.swapusage"],
                             capture_output=True, text=True, timeout=5)
        return parse_swap(out.stdout or "")
    except Exception:  # noqa: BLE001
        return None


@dataclass
class Amostra:
    """One memory reading. footprint holds bytes per role; None = not read."""
    w: float
    footprint: dict[str, int | None] = field(default_factory=dict)
    residente_motor: int | None = None
    pico_motor: int | None = None

    def total(self) -> int | None:
        if self.footprint.get("motor") is None:
            return None
        soma = 0
        for papel, v in self.footprint.items():
            if v is None:
                if papel == "web_aprox":
                    continue  # aprox: left out rather than guessed
                return None
            soma += v
        return soma


def ler_amostra(motor_pid: int | None) -> Amostra:
    papeis = classificar_processos(ler_processos(), motor_pid)
    fp: dict[str, int | None] = {}
    residente = pico = None
    for pid, papel in papeis.items():
        uso = parse_rusage_v4(_proc_pid_rusage(pid))
        if uso is None:
            fp[papel] = None
            continue
        if fp.get(papel, 0) is not None:
            fp[papel] = fp.get(papel, 0) + uso["footprint"]
        if papel == "motor":
            residente, pico = uso["residente"], uso["pico"]
    return Amostra(w=time.time(), footprint=fp, residente_motor=residente, pico_motor=pico)


# ---------------------------------------------------------------- sums


def classificar_amostra(w: float, ditados: list[dict]) -> str:
    """By the engine's wall instants: [aperta, solta) is recording and
    [solta, colar] is transcribing."""
    if not ditados or w < min(d["w_aperta"] for d in ditados):
        return "parado_antes"
    for d in ditados:
        if d["w_aperta"] <= w < d["w_solta"]:
            return "gravando"
        if d["w_solta"] <= w <= d["w_colar"]:
            return "transcrevendo"
    return "parado_depois"


def percentil(vals, p: int):
    """Nearest rank."""
    vals = sorted(vals)
    if not vals:
        return None
    return vals[max(1, ceil(p / 100 * len(vals))) - 1]


def _mediana(vals):
    vals = [v for v in vals if v is not None]
    return statistics.median(vals) if vals else None


def _mb(v):
    return None if v is None else v / MB


def _num(v) -> bool:
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def resumir(guiados: list[dict], todos: list[dict], amostras: list[Amostra]) -> dict:
    """The block's numbers from the engine's lines and the memory samples."""
    c: dict = {}
    curtas = [d for d in guiados[1:21] if d.get("limite") == 0]
    c["validos"] = len(curtas)
    c["cortados"] = sum(1 for d in guiados if d.get("limite") == 1)
    totais = [d["total"] for d in curtas]
    c["total_p50_ms"] = percentil(totais, 50)
    c["total_p90_ms"] = percentil(totais, 90)
    for etapa in medidor.ETAPAS:
        c[f"{etapa}_p50_ms"] = percentil([d[etapa] for d in curtas], 50)
    c["audio_p50_s"] = percentil([d["audio_s"] for d in curtas], 50)
    if guiados:
        c["aquecimento_total_ms"] = guiados[0]["total"]
    for i, d in enumerate(guiados[21:23], 1):
        c[f"longa_{i}_total_ms"] = d["total"]
        c[f"longa_{i}_audio_s"] = d["audio_s"]
    if todos:
        ultimo = todos[-1]
        for k in ("mlx_ativa", "mlx_reserva", "mlx_pico"):
            c[f"{k}_mb"] = _mb(ultimo.get(k))

    classes = [(a, classificar_amostra(a.w, todos)) for a in amostras]
    c["amostras"] = len(amostras)
    c["amostras_nao_lidas"] = sum(1 for a in amostras if a.total() is None)
    antes = [a for a, k in classes if k == "parado_antes"]
    c["total_parado_antes_mb"] = _mb(_mediana(a.total() for a in antes))
    if amostras:
        fim = amostras[-1].w
        janela = [a for a, k in classes if k == "parado_depois" and a.w >= fim - JANELA_PARADO_S]
    else:
        janela = []
    c["total_parado_mb"] = _mb(_mediana(a.total() for a in janela))
    for papel in PAPEIS:
        c[f"parado_{papel}_mb"] = _mb(_mediana(a.footprint.get(papel) for a in janela))
    c["motor_residente_mb"] = _mb(_mediana(a.residente_motor for a in janela))
    c["motor_pico_vida_mb"] = _mb(max((a.pico_motor for a in amostras
                                        if a.pico_motor is not None), default=None))
    for nome in ("gravando", "transcrevendo"):
        c[f"total_{nome}_mb"] = _mb(_mediana(a.total() for a, k in classes if k == nome))
    ocupado = [a.total() for a, k in classes
               if k in ("gravando", "transcrevendo") and a.total() is not None]
    c["total_pico_mb"] = _mb(max(ocupado)) if ocupado else None
    # the noise model loads on the first cleanup: engine footprint while the
    # warm-up is cleaned and transcribed, minus the engine at rest before it
    if guiados and antes:
        d = guiados[0]
        depois = _mediana(a.footprint.get("motor") for a in amostras
                          if d["w_solta"] <= a.w <= d["w_colar"])
        antes_motor = _mediana(a.footprint.get("motor") for a in antes)
        if depois is not None and antes_motor is not None:
            c["ruido_mem_mb"] = _mb(depois - antes_motor)
    return c


def _pct_ge(parte, todo, pct) -> bool:
    return _num(parte) and _num(todo) and todo > 0 and parte * 100 >= pct * todo


def decide(n: dict) -> str:
    """The plan's decision table, in its order. At most 2 fixes, largest first."""
    tp, pico = n.get("total_parado_mb"), n.get("total_pico_mb")
    if not _num(n.get("validos")) or n["validos"] < 20 or not _num(tp) or not _num(pico):
        return "R0"
    regras: list[str] = []
    t50 = n.get("total_p50_ms")
    ruido_tempo = _pct_ge(n.get("ruido_p50_ms"), t50, 15)
    if tp < 500 and pico < 1000:
        regras.append("R1")
        if ruido_tempo:
            regras.append("R3")
    else:
        web = n.get("parado_web_aprox_mb")
        orb = n.get("parado_orb_mb") if _num(n.get("parado_orb_mb")) else 0
        orb += web if _num(web) else 0  # web pages not read count as 0
        ruido_mem = n.get("ruido_mem_mb")
        tam = {
            "R2": n.get("mlx_reserva_mb") / tp if _pct_ge(n.get("mlx_reserva_mb"), tp, 15) else None,
            "R3": (max(ruido_mem / tp if _num(ruido_mem) else 0,
                       n["ruido_p50_ms"] / t50 if ruido_tempo else 0)
                   if _pct_ge(ruido_mem, tp, 15) or ruido_tempo else None),
            "R4": orb / tp if _pct_ge(orb, tp, 15) else None,
        }
        abertas = sorted((r for r, v in tam.items() if v is not None),
                         key=lambda r: -tam[r])[:2]
        regras += abertas
        if not abertas and (_pct_ge(n.get("mlx_ativa_mb"), tp, 50) or pico >= 2 * tp):
            regras.append("R5")
    if _num(n.get("texto_p50_ms")) and n["texto_p50_ms"] >= 100:
        regras.append("R6")
    foto, fres, res = n.get("foto_total_mb"), n.get("foto_mlx_reserva_mb"), n.get("mlx_reserva_mb")
    if _num(foto):
        explicado = max(0.0, fres - res) if _num(fres) and _num(res) else 0.0
        if (foto - tp - explicado) * 100 >= 30 * tp:
            regras.append("R7")
    return "+".join(regras) or "R8"


# ---------------------------------------------------------------- the block

CAMPOS = (
    "medicao", "medidor", "python", "mlx", "mlx_whisper",
    "validos", "cortados",
    "total_p50_ms", "total_p90_ms",
    "captura_p50_ms", "ruido_p50_ms", "tela_p50_ms", "transcricao_p50_ms",
    "texto_p50_ms", "colar_p50_ms", "resto_p50_ms", "audio_p50_s",
    "aquecimento_total_ms", "longa_1_total_ms", "longa_1_audio_s",
    "longa_2_total_ms", "longa_2_audio_s",
    "total_parado_antes_mb", "total_parado_mb", "total_gravando_mb",
    "total_transcrevendo_mb", "total_pico_mb",
    "parado_tray_mb", "parado_motor_mb", "parado_orb_mb", "parado_web_aprox_mb",
    "parado_miris_mb", "motor_residente_mb", "motor_pico_vida_mb",
    "mlx_ativa_mb", "mlx_reserva_mb", "mlx_pico_mb", "ruido_mem_mb",
    "swap_antes_mb", "swap_depois_mb", "amostras", "amostras_nao_lidas",
    "foto_total_mb", "foto_motor_mb", "foto_mlx_reserva_mb", "swap_foto_mb", "comparacao",
    "decisao",
)
_PALAVRAS = {"nao_lido", "completa", "incompleta", "foto"}
_VERSAO = re.compile(r"^\d+(\.\d+){1,3}$")
_NUMERO = re.compile(r"^-?\d+(\.\d+)?$")
_REGRA = re.compile(r"^R[0-8](\+R[0-8])*$")


def _valor(v) -> str:
    if _num(v):
        return str(v) if isinstance(v, int) else f"{v:.1f}"
    if isinstance(v, str) and (v in _PALAVRAS or _VERSAO.match(v) or _NUMERO.match(v)
                               or _REGRA.match(v)):
        return v
    return "nao_lido"


def formatar_bloco(campos: dict) -> str:
    """Only the fixed fields, only numbers, versions or listed words."""
    linhas = ["INICIO"] + [f"{k}={_valor(campos.get(k))}" for k in CAMPOS] + ["FIM"]
    return "\n".join(linhas)


# ---------------------------------------------------------------- the runs


class _Arquivo:
    """Reads the engine's new lines as they arrive."""

    def __init__(self, path: Path) -> None:
        self.path = path
        self._pos = 0

    def novas(self) -> list[dict]:
        try:
            with self.path.open(encoding="utf-8") as f:
                f.seek(self._pos)
                texto = f.read()
        except OSError:
            return []
        fim = texto.rfind("\n") + 1  # leave a half-written line for later
        self._pos += len(texto[:fim].encode("utf-8"))
        out = []
        for line in texto[:fim].splitlines():
            try:
                linha = json.loads(line)
            except ValueError:
                continue
            if isinstance(linha, dict):
                out.append(linha)
        return out


def _todas(path: Path) -> list[dict]:
    return _Arquivo(path).novas()


class _Fim(Exception):
    pass


def medir(pasta: Path, agora: Callable[[], float] = time.time,
          dormir: Callable[[float], None] = time.sleep,
          escrever: Callable[[str], None] | None = None,
          ler_amostra: Callable[[int | None], Amostra] = ler_amostra,
          ler_swap: Callable[[], float | None] = ler_swap) -> int:
    escrever = escrever or (lambda s="": print(s, flush=True))
    pasta = Path(pasta)
    pasta.mkdir(parents=True, exist_ok=True)
    flag, path = pasta / medidor.FLAG_NAME, pasta / medidor.FILE_NAME
    path.unlink(missing_ok=True)
    flag.touch()
    inicio = agora()
    arquivo = _Arquivo(path)
    cab: dict = {}
    todos: list[dict] = []
    guiados: list[dict] = []
    amostras: list[Amostra] = []
    campos: dict = {}
    estado = {"guiando": False}

    def ler_linhas() -> int:
        novos = 0
        for linha in arquivo.novas():
            if linha.get("tipo") == "cabecalho" and _num(linha.get("w")) and linha["w"] >= inicio:
                cab.clear()
                cab.update(linha)
            elif linha.get("tipo") == "ditado" and cab:
                todos.append(linha)
                if estado["guiando"]:
                    guiados.append(linha)
                    novos += 1
        return novos

    def tique(amostrar: bool = True) -> int:
        dormir(TICK_S)
        if agora() - inicio >= LIMITE_S:
            raise _Fim
        if amostrar:
            try:
                amostras.append(ler_amostra(cab.get("pid")))
            except Exception:  # noqa: BLE001 - one failed reading is not a stop
                pass
        return ler_linhas()

    def esperar(segundos: float) -> None:
        fim = agora() + segundos
        while agora() < fim:
            tique()

    completa = False
    try:
        escrever("Medição do Voxis: só números, nenhum áudio e nenhum texto ditado.")
        escrever("1. Feche o Voxis pelo menu (Sair) e abra de novo, do jeito de sempre.")
        escrever("2. Espere, sem ditar. Este Terminal avisa quando começar.")
        escrever("Feche o Safari e o Mail até o fim: as páginas deles somariam na conta do Voxis.")
        while not cab:
            if agora() - inicio >= CABECALHO_S:
                flag.unlink(missing_ok=True)
                escrever("o Voxis abriu de outra pasta ou não abriu")
                escrever("Volte ao ramo de antes com git switch <o ramo que você anotou no passo 1>, reabra o Voxis e avise o Parker.")
                return 2
            tique(amostrar=False)
        campos.update(medidor=cab.get("medidor"), python=cab.get("python"),
                      mlx=cab.get("mlx"), mlx_whisper=cab.get("mlx_whisper"))
        campos["swap_antes_mb"] = ler_swap()
        escrever("O Voxis abriu com o medidor. Espere 1 minuto sem ditar.")
        esperar(PARADO_ANTES_S)
        escrever("Abra um documento vazio no Editor de Texto e dite cada frase, uma por vez.")
        escrever("Pode errar a frase; só o tempo conta.")
        estado["guiando"] = True
        for i, (rotulo, frase) in enumerate(GUIA, 1):
            escrever(f"Frase {i} de {len(GUIA)} ({rotulo}): {frase}")
            while tique() == 0:
                pass
        estado["guiando"] = False
        escrever("Pronto. Espere 90 segundos sem ditar.")
        esperar(PARADO_DEPOIS_S)
        campos["swap_depois_mb"] = ler_swap()
        completa = True
    except (KeyboardInterrupt, _Fim):
        pass

    campos.update(resumir(guiados, todos, amostras))
    campos["medicao"] = "completa" if completa else "incompleta"
    campos["decisao"] = decide(campos)
    escrever("")
    escrever("Copie o bloco de números abaixo, inteiro, e mande ao Parker:")
    escrever(formatar_bloco(campos))
    if completa:
        escrever("No fim do dia, rode: .venv/bin/python -m laris medir foto")
    else:
        escrever("O medidor continua ligado. Para desligar e apagar os arquivos, rode:"
                 " .venv/bin/python -m laris medir foto")
    try:
        with path.open("a", encoding="utf-8") as f:
            f.write(json.dumps({"tipo": "resultado",
                                **{k: v for k, v in campos.items() if k in CAMPOS}}) + "\n")
    except OSError:
        pass
    return 0 if completa else 1


def foto(pasta: Path, agora: Callable[[], float] = time.time,
         dormir: Callable[[float], None] = time.sleep,
         escrever: Callable[[str], None] | None = None,
         ler_amostra: Callable[[int | None], Amostra] = ler_amostra,
         ler_swap: Callable[[], float | None] = ler_swap) -> int:
    """10 s of memory now, against the stored measurement; then the meter
    goes off and both files are removed."""
    escrever = escrever or (lambda s="": print(s, flush=True))
    pasta = Path(pasta)
    flag, path = pasta / medidor.FLAG_NAME, pasta / medidor.FILE_NAME
    linhas = _todas(path)
    guardado = next((l for l in reversed(linhas) if l.get("tipo") == "resultado"), {})
    cab = next((l for l in reversed(linhas) if l.get("tipo") == "cabecalho"), {})
    ditados = [l for l in linhas if l.get("tipo") == "ditado"]

    escrever("Foto do fim do dia: 10 segundos lendo a memória do Voxis.")
    amostras: list[Amostra] = []
    try:
        fim = agora() + FOTO_S
        while agora() < fim:
            dormir(TICK_S)
            try:
                amostras.append(ler_amostra(cab.get("pid")))
            except Exception:  # noqa: BLE001
                pass
    except KeyboardInterrupt:
        escrever(formatar_bloco({"medicao": "incompleta", "decisao": "R0"}))
        return 1

    campos = {k: v for k, v in guardado.items() if k in CAMPOS}
    campos["foto_total_mb"] = _mb(_mediana(a.total() for a in amostras))
    campos["foto_motor_mb"] = _mb(_mediana(a.footprint.get("motor") for a in amostras))
    campos["foto_mlx_reserva_mb"] = _mb(ditados[-1].get("mlx_reserva")) if ditados else None
    campos["swap_foto_mb"] = ler_swap()
    tp = campos.get("total_parado_mb")
    if _num(tp) and tp > 0 and _num(campos["foto_total_mb"]):
        campos["comparacao"] = (campos["foto_total_mb"] - tp) / tp * 100
    else:
        campos["comparacao"] = None
    campos["medicao"] = "foto"
    campos["decisao"] = decide(campos)
    escrever("Copie o bloco de números abaixo, inteiro, e mande ao Parker:")
    escrever(formatar_bloco(campos))
    flag.unlink(missing_ok=True)
    path.unlink(missing_ok=True)
    escrever("O medidor foi desligado e os arquivos dele foram apagados.")
    escrever("Para voltar: git switch <o ramo que você anotou no passo 1> e reabra o Voxis.")
    return 0


def main(argv: list[str]) -> int:
    pasta = medidor.config_dir()
    if argv == []:
        return medir(pasta)
    if argv == ["foto"]:
        return foto(pasta)
    print("uso: python -m laris medir [foto]")
    return 2
