# voxis no Mac: medir a memória e o tempo do ditado no M1 Pro, e corrigir por uma tabela fixa

**Track:** F
**Settled mid-build:** none
**Break the plan:** not owed - trilha F (a rodada Vera + especialista é só da trilha C; aqui nada envolve dinheiro, dado apagado, segurança ou produção, e tudo volta com um `git switch`)

- **O quê:** plano único tlc-spec-lean 3.3.0 da cadeia 20261226-voxis-mac (trilha F, pedido do Parker, mensagem 01365686; G1 em `decisions.md`). A S1 mede, no Mac do Sammy, a memória do Voxis (parada, gravando, transcrevendo) e o tempo de soltar a tecla até colar, por etapa. Depois, uma tabela fixa diz o que corrigir.
- **Estado:** G2 aprovado em 2026-12-27. Nada foi construído nem medido no Mac.
- **SHA-256:** no `STATE.md` da cadeia e no relatório do Pietro (o arquivo não carrega o próprio hash).
- **Base:** `sammyjdev/voxis`, ramo `master`, commit e2971bf21bfc579bf3cacb207cc97063ecd6fd7a (F-01). Ramo de trabalho: `dev/mac-medicao`. PR draft para `master`, sem merge. As citações `arquivo:linha` são desse commit; sem outra pasta indicada, ficam em `packages/laris/laris/`.
- **Dono:** Pietro (plano). Depois do G2, a Dani constrói, a Rita revisa uma vez, e o merge é só do Sammy.
- **Decisão pedida:** Aprovar ou Pedir mudança. Aprovar aceita as recomendações de Q1 a Q5 (`## Assumptions`), salvo a que o Sammy trocar.
- **Approved:** 2026-12-27, Sammy, G2, literal: "aprovar" (sem comentário: aceita Q1 a Q5 como recomendado). sha256 antes desta linha: 65498c318cdba4ca7c2404df44b3ad894c55d24f20cb03dd959d787a296374d3. Cobre o plano e, na trilha F, o push do ramo e o PR draft. Não cobre merge, publicação, API paga nem ação fora do plano.

**Builder: Dani.** O caminho do ditado roda em várias threads e a medição só acontece no Mac do Sammy.

**Minutos do Sammy (estimativa, sem medição):** cerca de 15 por rodada: 1 para receber, 12 na medição guiada, 1 na foto do fim do dia, 1 para voltar. O normal são 2 rodadas (a S1 e uma nova medição depois das correções), cerca de 30 minutos. O máximo são 4, cerca de 60: mais 1 se a primeira sair inválida (R0) e mais 1 se a nova medição falhar no tempo ou no pico. O G2 e a leitura do PR ficam fora dessa conta.

Tests: atdd. Há testes do laris e decisões gravadas (F-20, F-02). O critério 1 fixa, antes de qualquer mudança, a ordem das chamadas do ditado por tecla, porque nos testes lidos não achei nenhum que cubra esse caminho inteiro.

## Problem

O Sammy usa o Voxis num Mac M1 Pro de 16 GB e o que mais incomoda é "o problema de memoria" (G1). Não há número dele: nem quanto o Voxis ocupa, nem quando. O pedido também é "tentar otimizar a velocidade e memoria".

O que o código mostra hoje:

1. O modelo de voz fica carregado enquanto o Voxis está aberto, por decisão gravada em 2026-07-27. A medição daquela data deu 276 MB, logo depois de abrir e antes do primeiro ditado (F-02). Ela não cobre o que vem depois.
2. No primeiro ditado, a limpeza de ruído carrega um segundo modelo, e ele nunca sai da memória (F-04).
3. O motor de transcrição (MLX, a biblioteca da Apple) guarda memória já usada para reaproveitar. O Voxis não põe limite nem limpa essa reserva (F-06, F-07, F-08).
4. A bolinha na tela (o orb) é outro processo, com uma página web dentro. Ela só se esconde; o processo continua vivo (F-12).
5. O tempo por etapa não é gravado no ditado por tecla. A limpeza de ruído roda sobre a gravação inteira depois de soltar a tecla, então entra na espera (F-04).

"RAM alta" é a leitura do Parker, não uma medição. A S1 confirma ou derruba essa leitura.

Quando isto terminar, o Sammy vê no Monitor de Atividade um Voxis que ocupa menos memória depois do uso, com o texto colado no mesmo tempo ou antes, e com os números de antes e de depois medidos no Mac dele.

## Must never

| Must never | Mechanism | Criterion |
| --- | --- | --- |
| uma frase do teste virar comando do Voxis ("abre ...", "fecha ...") e abrir ou fechar algo no Mac | nenhuma frase do guia começa com verbo de comando; um teste passa todas pela rota real (F-28) | 9 |
| voz ou texto sair do Mac | o medidor e o comando não abrem microfone nem conexão fora de 127.0.0.1; quem envia o bloco de números é o próprio Sammy | 10 |
| texto ditado na saída, no arquivo de medição ou no log | o medidor só recebe nomes fixos de etapa e números; teste com uma frase-isca; o log passa a gravar só tamanho e tempo | 7, 8 |
| caminho pessoal ou nome de usuário na saída | a saída tem lista fixa de campos e só aceita número, versão ou palavra da lista | 14 |
| ditado perdido por causa do medidor ou da correção | toda chamada do medidor engole o próprio erro; a linha é escrita depois de colar; limpar a reserva também vem depois de colar | 4, 6, 24 |
| ficar mais lento para gastar menos memória sem o Sammy aceitar | cada correção passa pela trava de tempo; se falhar, é desfeita | 31 |
| perder a permissão de microfone, Acessibilidade ou Monitoramento de Entrada | nada em `apps/tray` muda, o VOXIS.app não é recompilado nem assinado de novo, e o motor continua aberto pelo VOXIS.app | 19 |
| número medido que ninguém mediu | valor não lido sai `nao_lido`, nunca 0; o PR diz "medição pendente: só o Sammy mede, no Mac dele" | 12, 20 |
| mudar modelo, idioma, limpeza de ruído ou orb sem o Sammy aceitar | a S1 não muda nenhum deles; as correções dependem de Q3 e Q4 | 2, 22, 26 |
| escrita em master, merge, tag, release ou disparo de workflow por agente | push só de `dev/mac-medicao` e PR draft | 20 |

## External behavior

| Behavior relied on | Verified by | Evidence |
| --- | --- | --- |
| o número "Memória" do Monitor de Atividade é o *physical footprint*, não a memória residente (RSS) | doc - manual do `footprint(1)` da Apple | F-10: "all report values from the process footprint ledger" (data em Sources) |
| o sistema informa footprint e memória residente de outro processo do mesmo usuário, sem sudo | doc - manual do `footprint(1)` e cabeçalho do xnu. Parcial: não vi a checagem de permissão no código do kernel (L-05) | F-10 e F-11. Se a leitura falhar, sai `nao_lido` e vale R0; o motor sempre lê a si mesmo |
| o MLX guarda memória já usada e só a devolve com limite ou limpeza | doc - MLX 0.33.0 e código do alocador | F-07, F-08. A versão instalada no Mac é L-02 |
| depois de `clear_cache()`, a reserva lida é zero | doc - MLX 0.33.0, `clear_cache` | F-07: "After calling this, get_cache_memory() should return 0." |
| o modelo fica preso na memória do processo e não há função para soltá-lo | doc - código do mlx-whisper em 796f5b5 | F-09 |

## Shape

A S1 reaproveita o caminho do ditado que já existe e só acrescenta marcas de tempo nele, desligadas por padrão. As contas, o texto da saída e a tabela de decisão ficam em funções puras, com testes que rodam em Linux.

1. tecla solta -> `hotkey.PushToTalk` (exists) - `hotkey.py:104-109`: marca o instante em que a tecla foi solta (S1)
2. `daemon.run` (exists) - `daemon.py:233-264`: marca o começo e o fim da transcrição e pede a linha de números depois de colar (S1); chama a limpeza da reserva (S2)
3. `audio_capture.record_while` (exists) - `audio_capture.py:110-144`: marca o fim da gravação e o fim da limpeza de ruído (S1)
4. `transcriber.Transcriber` (exists) - `transcriber.py:65-87`: não muda na S1; ganha a limpeza da reserva do MLX (S2)
5. `dictation.type_text` (exists) - `dictation.py:37-90`: marca antes e depois do Cmd+V (S1)
6. `overlay.Overlay` (exists) - `overlay.py:21-50`: não muda na S1; fecha o processo do orb quando parado (S3)
7. `medidor` (new) - guarda as marcas, lê memória e escreve uma linha de números por ditado em `~/.config/voice-at/` (S1)
8. `medir` (new) - comando que guia o Sammy, lê a memória de todos os processos do Voxis, faz as contas e aplica a tabela (S1)
9. out: o bloco de números no Terminal, que o Sammy copia e manda ao Parker

```mermaid
flowchart LR
    HK["1. hotkey.PushToTalk - exists"] --> DR["2. daemon.run - exists"]
    DR --> RW["3. audio_capture.record_while - exists"]
    DR --> TR["4. transcriber.Transcriber - exists"]
    DR --> TT["5. dictation.type_text - exists"]
    DR --> OV["6. overlay.Overlay - exists"]
    HK --> MD["7. medidor - new"]
    RW --> MD
    TT --> MD
    DR --> MD
    MD --> CM["8. medir - new"]
    CM --> OUT["9. bloco de números - new"]
```

**Changes underneath**

| Front | What changes |
| --- | --- |
| domain | none - nenhum termo muda de sentido |
| stored data | dois arquivos novos em `~/.config/voice-at/`: `laris-medir-ligado` (liga o medidor) e `laris-medicao.jsonl` (só números). Os dois são apagados por `medir foto`. Nada a migrar |
| readers | só o comando `medir` lê o arquivo novo. O `laris.log` passa a ter tamanho e tempo no lugar do texto (critério 8, Q5); quem o lê são pessoas |
| shared code | `record_while` é chamado só em `daemon.py:240`; `type_text` do Mac só por `platform/macos.py:25-27`, que `daemon.run` e o mãos livres (`daemon.py:110-144`) usam; `_on_release` só pelo ouvinte em `hotkey.py:119`; `Transcriber` por `platform/macos.py:12`, que o miris também usa em `packages/miris/miris/pipeline.py:45-58`; `Overlay` por `platform/macos.py:31` e `platform/linux.py:82`. Critérios 2 e 25 protegem miris e Linux |

Data: none - nenhum banco ou formato lido por outro programa; os dois arquivos acima são temporários.

```mermaid
stateDiagram-v2
    [*] --> desligado
    desligado --> ligado: medir cria o arquivo-chave e o Sammy reabre o Voxis
    ligado --> bloco: 23 ditados e a espera final
    ligado --> incompleta: Ctrl+C ou 30 minutos
    bloco --> desligado: medir foto apaga os dois arquivos
    incompleta --> desligado: medir foto apaga os dois arquivos
```

## Surface

None - nothing consumed outside (dois subcomandos locais do laris, `medir` e `medir foto`, no mesmo molde do `toggle` que já existe em `__main__.py`; nenhuma rota nova)

## Landing

None - nada aqui é porta de mão única. O medidor vem desligado, os arquivos são temporários e `git switch` volta ao código anterior. Decisões, cada uma com o motivo:

- **AD-001, entrega pelo código-fonte, sem build.** O VOXIS.app abre o motor em Python da pasta do repo (F-15), instalada em modo editável (F-16). Trocar o ramo dessa pasta e reabrir o Voxis já roda a versão com o medidor. Não há download, assinatura nem instalação, e o VOXIS.app não muda.
- **AD-002, a régua é o footprint.** É o número que o Sammy vê no Monitor de Atividade (F-10). A S1 grava também a memória residente, só para comparar com os 276 MB de 2026-07-27.
- **AD-003, o motor é medido como o Sammy usa.** Rodar o motor pelo Terminal mudaria o dono das permissões. Por isso o comando só observa o Voxis aberto do jeito normal.
- **AD-004, a correção sai só da tabela.** Só S2, S3 e o ajuste A1 estão prontos para abrir. O resto para e volta com os números.
- **AD-005, duração por relógio monotônico, alinhamento por hora do sistema.** A documentação do Python não garante que o relógio monotônico seja comparável entre processos (F-24). Cada duração fica dentro do motor; a hora do sistema só classifica as amostras de memória, lidas 5 vezes por segundo.

**Heavy loads:** none - na VPS rodam só testes com motor falso; o modelo de voz só roda no Mac do Sammy.
**If a measured gate fails:** no tempo (critério 31) ou no pico (critério 30), uma correção e mais uma medição com o mesmo comando; a segunda falha desfaz a correção, para e vai ao Parker. Se só a queda de memória ficar abaixo de 30%, nada é desfeito nem medido de novo: o Parker leva o número ao Sammy.

## Tabela de decisão

`total_parado` é a soma do footprint de todos os processos do Voxis nos últimos 30 s da espera final. `total_pico` é a maior soma lida durante os ditados. Tempo é sempre de soltar a tecla até colar, nos 20 ditados curtos. Modelo é a memória ativa do MLX e reserva é a memória em reserva do MLX, as duas lidas pelo motor na linha do último ditado. O comando aplica as regras na ordem e imprime `decisao=`.

| Regra | O que a medição mostra | O que abre | De onde sai |
| --- | --- | --- | --- |
| R0 | menos de 20 ditados válidos, ou footprint `nao_lido` | repetir uma vez; a segunda falha para e vai ao Parker | critérios 12 e 14 |
| R1 | `total_parado` < 500 MB e `total_pico` < 1000 MB | "RAM alta" não se confirmou: nenhuma correção de memória. O Sammy roda `medir foto` quando o incômodo aparecer. As regras de tempo continuam valendo | 500 MB é cerca de 3% de 16 GB; o arquivo do modelo já tem 442 MB (F-02) |
| R2 | reserva do MLX parada >= 15% de `total_parado` | **S2**: limpar a reserva depois de colar | `transcriber.py:77-86` não limita nem limpa (F-06) |
| R3 | limpeza de ruído >= 15% de `total_parado`, ou >= 15% do tempo (p50) | **A1**: desligar "Redução de ruído" na janela de configurações, sem código, só com o sim da Q3 | `audio_capture.py:20-52` e `:142-143`; `config.py:27`; seletor em `apps/tray/index.html` (F-04, F-05) |
| R4 | orb e as páginas web dele >= 15% de `total_parado` | **S3**: fechar o orb depois de 30 s parado, só com o sim da Q4 | `overlay_app.py:133` só esconde; `overlay.py:33-34` já reabre sozinho (F-12) |
| R5 | nenhuma de R2 a R4, e o modelo >= 50% de `total_parado` ou `total_pico` >= 2x `total_parado` | parar. Só modelo menor ou descarregar o modelo ajudaria, e os dois mudam qualidade ou tempo: decisão do Sammy, pelo Parker | decisão gravada de manter o modelo carregado (F-02, F-09) |
| R6 | `texto` (área de transferência) p50 >= 100 ms | voltar ao Pietro com o número | `dictation.py:45-61` roda `pbpaste` e `pbcopy` antes de colar (F-13) |
| R7 | foto do fim do dia >= 30% acima de `total_parado`, sem que a reserva do MLX explique | parar e voltar ao Pietro: cresce com o tempo, e nenhuma causa foi achada no código | a fila de `daemon.py:168` não tem limite, mas guarda eventos pequenos (F-22) |
| R8 | nada acima | fechar a cadeia com os números | |

Os limites são escolha minha, não medição. Uso 15% porque duas correções desse tamanho somam a meta de 30%; abaixo disso, a mudança não paga o risco. Se só uma correção abrir, a queda pode ficar abaixo de 30%; nesse caso vale a regra de `## Meta`. Valem no máximo 2 correções, da maior para a menor, e depois uma nova medição. Se a transcrição em si dominar o tempo, isso só é registrado: trocar o modelo é decisão de produto.

## Meta

Proposta para a Q2, em comparação com a medição da S1, no mesmo Mac e com o mesmo comando:

- **Memória:** `total_parado` cai pelo menos 30%. O pico não sobe mais de 5%.
- **Tempo:** de soltar a tecla até colar, nem o caso típico (p50) nem os mais lentos (p90) pioram mais de 5% ou 50 ms, o que for maior. A folga só cobre a variação entre duas medições; não é licença para piorar.
- **Ganho de tempo:** se houver, é informado. Não é prometido.
- **Se a memória cair menos de 30% e o tempo não piorar:** a correção fica, porque o ganho é real. A meta é registrada como não alcançada, com o número, e o Sammy decide se para ali.
- **Se "RAM alta" não se confirmar (R1):** a meta de memória não se aplica; vale só a de tempo.

Por que 30% e não mais: o modelo de voz continua carregado por decisão gravada (F-02), para o ditado responder na hora. O que dá para cortar é o que está em volta dele. Se a S1 mostrar que quase tudo é o modelo (R5), a meta não se alcança sem trocar ou descarregar o modelo, e o Sammy decide com o número na mão.

## Gate

Command: `.venv/bin/python -m pytest -q --deselect tests/test_audio_capture.py::test_denoise_on_changes_audio` (em `packages/laris`, igual ao `linux.yml:42`)

- O PR draft dispara o `linux.yml`, que roda esse comando (F-17). O gate vale quando o job `python` do PR fica verde.
- Se o ambiente completo não montar na VPS sem sudo (o CI instala `libportaudio2` com sudo), a Dani roda localmente os testes novos e diz isso no PR. O resultado que conta é o do CI.
- `git diff --name-only e2971bf` lista só arquivos de `packages/laris/`.

## Quem confere o quê

| Na VPS, em Linux (Dani e Rita) | Só no Mac do Sammy |
| --- | --- |
| ordem das chamadas do ditado, com motor falso | se a leitura de memória funciona no macOS dele |
| contas de p50, p90 e soma das etapas | todo número de memória e de tempo |
| leitura dos campos de memória sobre bytes montados à mão | quais processos do orb aparecem |
| formato da saída e ausência da frase-isca | se o Voxis abre da pasta que o comando espera |
| cada regra da tabela, com números inventados e rotulados como exemplo | se o ditado continua igual no uso |

Ninguém da equipe tem Mac. Nenhum número deste plano foi medido no Mac do Sammy.

## Roteiro do Sammy

1. No Terminal, cole (se a pasta do voxis for outra, troque só a primeira parte):
   `cd ~/code/voxis && git fetch origin && git switch dev/mac-medicao && cd packages/laris && .venv/bin/python -m laris medir`
   Se o git reclamar de mudança local, pare e avise o Parker. Nada foi alterado.
2. O comando pede para fechar o Voxis pelo "Sair" e abrir de novo. Espere 1 minuto sem ditar.
3. Abra um documento vazio no Editor de Texto. Dite, uma por vez, as frases que o Terminal mostra: 1 de aquecimento, 20 curtas e 2 longas. Pode errar a frase; só o tempo conta. Não faça reunião gravada durante o teste.
4. Espere 90 segundos sem ditar. O Terminal mostra um bloco entre `INICIO` e `FIM`. Copie e mande ao Parker. Só há números nele.
5. Use o Voxis normalmente. No fim do dia, ou quando o incômodo aparecer, rode na mesma pasta: `.venv/bin/python -m laris medir foto`. Mande o segundo bloco.
6. Para voltar: `git switch -` e reabra o Voxis.

Se o Voxis não abrir depois do passo 1, faça o passo 6 e avise o Parker.

## tray-build e GrantMic

- **Não atrapalha a S1.** O Sammy recebe a versão pelo código-fonte (AD-001); nenhum build do tray entra no caminho.
- **Afeta o master, pela leitura do código.** O `GrantMic.app` não está no git: está no `.gitignore` do tray e é gerado por `build-mic-helper.sh`. O `tauri.conf.json:29` o exige como recurso desde o commit 48f0b38 (2026-07-28). No `tray-build.yml`, o `cargo test` (linhas 41-43) roda antes do passo que o gera (linha 47), e o Tauri dá erro quando o recurso não existe (F-18, F-19). O defeito está em e2971bf, então o job do macOS deve falhar também no master. Não vi nenhuma execução no master (L-07).
- **Corrigir fica fora deste plano**, porque a S1 não precisa. Só vira trabalho quando o Sammy quiser um instalador do Mac feito pelo GitHub.

## Testes antigos que mudam

- `tests/test_daemon.py:523` espera `'teste de ditado'` na linha do mãos livres. Com o sim da Q5, passa a esperar `15 caracteres` no lugar do texto; o resto da linha (`audio=1.5s, stt=0.42s, amp=0.0000`) fica igual. Nenhum outro teste muda.

## Lacunas

- L-01: não existe medição no Mac do Sammy. A única medição citada é de 2026-07-27, num "M-series Mac" sem modelo dito.
- L-02: as versões de mlx e mlx-whisper instaladas no Mac dele. A S1 imprime as duas.
- L-03: qual commit e qual pasta o Mac dele roda hoje. O comando percebe se o Voxis abriu de outra pasta (critério 11).
- L-04: se a versão instalada do MLX lê o modelo direto do arquivo. Isso muda o que é footprint e o que é residente; por isso a S1 grava os dois.
- L-05: a checagem de permissão do kernel para ler a memória de outro processo do mesmo usuário não foi vista. Há saída: `nao_lido` e R0.
- L-06: as páginas web do orb rodam em processos do sistema (`com.apple.WebKit`). O comando atribui ao Voxis as que surgem depois de ele abrir; é aproximação, e o campo sai marcado `aprox`.
- L-07: nenhuma execução do `tray-build` no master foi vista, nem a versão do Tauri fixada no `Cargo.lock`.
- L-08: o BACKLOG diz que a limpeza de ruído custa 17% do tempo por ditado (F-21), sem máquina nem condição. Não uso esse número.
- L-09: a soma do footprint de vários processos pode contar memória compartilhada mais de uma vez. O erro é o mesmo antes e depois.

## Criteria

### S1: medidor de memória e tempo que o Sammy roda com um comando (P1)

O Sammy roda um comando, dita 23 frases e devolve um bloco só com números, que já diz qual regra da tabela vale.

**Acceptance Criteria**

1. WHEN um ditado por tecla roda em `daemon.run` com motor falso THEN o teste SHALL confirmar esta ordem de chamadas: `overlay.show(kind)`, `ducker.duck`, `record_while`, `overlay.show("transcribing")`, `transcribe`, `type_text`, `ducker.restore`, `overlay.hide`
   - o teste entra verde sobre e2971bf, antes de qualquer mudança no código
2. WHILE o arquivo `laris-medir-ligado` não existe na partida, o Voxis SHALL manter a ordem do critério 1, não criar arquivo e não ler memória
   - vale também para o backend de Linux e para o miris
3. WHEN o motor parte com `laris-medir-ligado` presente THEN o medidor SHALL gravar uma linha de cabeçalho com `medidor=1`, o número do processo e as versões de python, mlx e mlx-whisper
4. WHEN o Cmd+V de um ditado por tecla foi enviado THEN o medidor SHALL gravar uma linha com `captura`, `ruido`, `tela`, `transcricao`, `texto`, `colar`, `resto` e `total` em milissegundos, a duração do áudio e a memória do MLX ativa, em reserva e no pico
   - `captura` começa quando a tecla é solta e `total` termina no Cmd+V; a pausa de 0,3 s e a devolução da área de transferência (`dictation.py:82-90`) ficam fora
   - uma gravação cortada no limite de 30 s sai com `limite=1` e não entra nas contas
5. WHEN as etapas de um ditado são somadas THEN a soma SHALL ser igual a `total`, com diferença de até 1 ms
6. IF o medidor falha ao ler memória, ler relógio ou escrever o arquivo THEN o Voxis SHALL colar o mesmo texto e seguir pronto para o próximo ditado
7. WHEN o motor falso devolve a frase-isca `ABACAXI-7731` THEN o arquivo de medição e a saída de `medir` SHALL ter zero ocorrências dela
8. WHEN um ditado termina, por tecla ou em mãos livres, THEN o log SHALL gravar o número de caracteres, a duração e o tempo, e zero ocorrências do texto
   - pontos: `daemon.py:131`, `:253` e `:291`; vale só com o sim da Q5
9. WHEN o Sammy roda `python -m laris medir` THEN o comando SHALL pedir para fechar e reabrir o Voxis, medir 60 s parado, mostrar 1 frase de aquecimento, 20 curtas e 2 longas, medir 90 s parado e imprimir o bloco
   - as curtas são as 20 de `scripts/stt_bench/voice-phrases.tsv`, com uma troca: "Abre um pull request contra a master." vira "Quero abrir um pull request contra a master.", porque "abre" no começo é comando e nada seria colado (F-28); cada longa junta frases dessa lista até cerca de 20 s de fala
   - teste: as 23 frases passam por `route_utterance` com a sessão parada; as 23 chegam à função de colar, com 0 chamadas ao painel
   - a próxima frase aparece quando a linha do ditado anterior chega; o comando nunca lê o teclado, para um texto colado no Terminal não virar comando
   - ditado vazio ou curto demais não gera linha: a mesma frase continua na tela até sair
10. WHILE `medir` ou `medir foto` roda, o comando SHALL não abrir microfone, não pedir sudo e não conectar a endereço diferente de 127.0.0.1
11. IF o Voxis reaberto não grava o cabeçalho em 180 s THEN o comando SHALL sair com código 2 e a mensagem "o Voxis abriu de outra pasta ou não abriu", sem imprimir número
12. WHEN o comando lê a memória de um processo THEN ele SHALL usar o footprint e a memória residente que o sistema informa, e escrever `nao_lido` para o que não conseguir ler
    - posições dos campos: residente 6, footprint 7 e pico de footprint 28, depois dos 16 bytes do uuid (F-11); o teste monta os bytes à mão
    - os processos são tray, motor, orb, páginas web do orb (`aprox`) e miris, se estiver aberto
13. WHEN uma amostra de memória é lida THEN o comando SHALL classificá-la como `parado_antes`, `gravando`, `transcrevendo` ou `parado_depois` pelos instantes gravados pelo motor
    - `total_parado` é a mediana dos últimos 30 s de `parado_depois`
14. WHEN a medição termina THEN o bloco SHALL ter até 60 linhas `campo=valor` entre `INICIO` e `FIM`, com campos de uma lista fixa e valores que são número, versão, `nao_lido` ou palavra da lista
    - traz p50 e p90 de `total` e p50 de cada etapa (posto mais próximo, 20 curtas), o aquecimento e as longas à parte, a troca com o disco (swap) antes e depois, `validos=` e `decisao=`
    - a memória da limpeza de ruído é o footprint do motor depois da primeira limpeza menos o de antes
15. IF o Sammy aperta Ctrl+C ou passam 30 minutos THEN o comando SHALL imprimir o que já leu com `medicao=incompleta` e sair com código 1
16. WHEN os números entram em `decide` THEN ela SHALL devolver a regra da `## Tabela de decisão`, com um teste por regra de R0 a R8 e um no valor exato de cada limite
    - reserva em 15,0% de `total_parado` abre R2; em 14,9% não abre
17. WHEN o Sammy roda `medir foto` THEN o comando SHALL ler a memória por 10 s, comparar com o `total_parado` guardado, imprimir o segundo bloco com `decisao=` e apagar os dois arquivos
    - sem medição guardada, o bloco sai com `comparacao=nao_lido`
18. WHILE o medidor está ligado, o arquivo de medição SHALL parar de crescer em 2000 linhas
19. WHEN a S1 fica pronta THEN `git diff --name-only e2971bf` SHALL listar só arquivos de `packages/laris/`, sem mudança em `requirements*.txt` nem `pyproject.toml`
20. WHEN o PR draft da S1 abre THEN o corpo SHALL dizer "medição pendente: só o Sammy mede, no Mac dele", e a Dani para até o Parker trazer o bloco

### Medição do Sammy depois da S1

A tabela decide. A Rita revisa a S1 antes de o Sammy rodar.

**Acceptance Criteria**

21. WHEN o Parker recebe o bloco THEN ele SHALL registrar os números em `decisions.md` e abrir só o que a linha `decisao=` nomeia, com no máximo 2 correções
22. WHERE a decisão inclui R3 e a Q3 foi sim, o Sammy SHALL escolher "Desligada" em "Redução de ruído", na janela de configurações do VOXIS, e clicar em "Salvar ditado"
    - a tela já reinicia o motor; nenhuma linha de código muda; "Ligada" desfaz

### S2: devolver a reserva de memória do MLX depois de colar (P2, só com R2)

Depois de cada ditado, o Voxis devolve ao Mac a memória que o motor guardava sem usar.

**Acceptance Criteria**

23. WHEN um ditado termina no Mac, por tecla ou em mãos livres, THEN o motor SHALL chamar `clear_cache` do MLX uma vez, depois de `type_text` voltar
24. IF `clear_cache` falha THEN o Voxis SHALL manter o texto colado e seguir pronto para o próximo ditado
25. WHERE o backend é o de Linux ou quem chama é o miris, o motor SHALL fazer zero chamadas a `clear_cache`

### S3: fechar o orb quando parado (P2, só com R4 e a Q4 sim)

Com o Voxis parado, o processo da bolinha sai da memória e volta no próximo ditado.

**Acceptance Criteria**

26. WHEN passam 30 s desde `overlay.hide` sem novo ditado THEN o `Overlay` do Mac SHALL encerrar o processo do orb
27. WHEN um ditado começa com o orb encerrado THEN o `Overlay` SHALL abrir o processo de novo sem que a gravação espere por ele
    - o orb pode aparecer um pouco depois do começo da fala; é a mudança visível da Q4
28. WHILE há gravação ou transcrição em curso, o `Overlay` SHALL manter o processo do orb aberto
29. WHERE o backend é o de Linux, o `Overlay` SHALL manter o comportamento de e2971bf

### Nova medição depois das correções

O mesmo comando, no mesmo Mac, contra o bloco da S1.

**Acceptance Criteria**

30. WHEN o Sammy roda `medir` com uma correção aberta por memória THEN `total_parado` SHALL ser até 70% do valor da S1 e `total_pico` até 105%
    - queda menor que 30%, com o pico e o critério 31 dentro do limite: a correção fica, a meta sai como não alcançada e o Sammy decide
31. WHEN o Sammy roda `medir` com as correções THEN o p50 e o p90 de `total` SHALL ficar até 5% ou 50 ms acima dos da S1, o que for maior
    - se a S2 falhar aqui, a única correção é trocar a limpeza por um limite de 256 MB na reserva (`set_cache_limit`)
    - se falhar de novo, a correção que piorou o tempo é desfeita e o Parker leva os números ao Sammy


## Out of scope

- Windows: segue na cadeia 20261224-voxis-windows-latencia, que este plano não toca.
- Trocar o modelo, o idioma ou a qualidade, ou descarregar o modelo quando parado: decisão de produto, só com R5.
- Reescrever em Rust ou usar serviço na nuvem.
- Medir o mãos livres e as reuniões no teste guiado. O miris carrega uma segunda cópia do modelo ao processar uma reunião (F-27); a foto mostra o miris se ele estiver aberto.
- Corrigir o job do macOS no `tray-build` (ver `## tray-build e GrantMic`).
- Limpar o `laris.log` que já existe no Mac: é do Sammy. O Voxis guarda o log atual e um anterior, e troca os dois a cada partida (F-14).

## Assumptions

| Assumption | Chosen default | Rationale | Confirmed? |
| --- | --- | --- | --- |
| Q1: o que é "problema de memória" | número alto do Voxis no Monitor de Atividade | é a leitura do Parker; a S1 também pega pico, crescimento e troca com o disco, então outra resposta muda a ênfase, não o comando | y |
| Q2: a meta | memória parada 30% menor; tempo sem piorar mais de 5% ou 50 ms, o que for maior | ver `## Meta`; é relativa porque não existe medição de partida. Se cair menos de 30% sem perder tempo, a correção fica e o Sammy decide se para | y |
| Q3: desligar a limpeza de ruído, se R3 | sim | é a única parte que pesa na memória e no tempo; a opção já existe na tela e volta com um clique. Risco: ditado pior em lugar barulhento | y |
| Q4: fechar o orb quando parado, se R4 | sim | não atrasa a gravação; a bolinha pode aparecer um pouco depois | y |
| Q5: tirar o texto ditado do log local | sim | hoje o `laris.log` guarda no Mac o que foi ditado (F-14); tamanho e tempo bastam para achar defeito | y |

**Open questions:** none

## Answers

- Sammy (G2, 2026-12-27, literal): "aprovar" - Assumptions Q1, Q2, Q3, Q4 e Q5 com a coluna "Chosen default".

- Sammy (pedido, literal): "O voxis seria mac e nao windows" - criteria 1 a 31, todos no Mac
- Sammy (pedido, literal): "Manter os dois mas o mac é mais importante" - Out of scope (Windows segue na outra cadeia)
- Sammy (G1 item 1, 2026-12-26, literal): "1 - é o problema de memoria" - criteria 12, 13 e 30; Assumptions Q1
- Sammy (G1 item 2, 2026-12-26, literal): "2 - m1 pro 16gb" - criteria 9 e 21 (a medição é nesse Mac); R1 usa os 16 GB
- Sammy (G1 item 3, 2026-12-26, literal): "3 -  tentar otimizar a velocidade e memoria" - criteria 30 e 31; Assumptions Q2 (o 0,7 s que o Parker recomendou não foi aceito como meta)
- Sammy (G1 item 4, 2026-12-26, literal): "4 - ok" - criteria 20 e 21 (medir antes de mexer)

## Differences from the source

None - the product matches the source

## Sources

Repo em e2971bf, lido pelo App do OpenBot em 2026-12-26. Páginas externas abertas entre 00:11 e 00:18 UTC de 2026-12-27 (noite de 2026-12-26 no Brasil).

| Fato | O que diz | Fonte |
| --- | --- | --- |
| F-01 | `master` está em e2971bf, protegido; não há ramo de Mac em andamento | lista de ramos do repo |
| F-02 | "Measured on an M-series Mac": 276 MB residentes com o modelo carregado, 290 MB depois do aquecimento, antes do primeiro ditado; modelo de 442 MB; manter o modelo carregado foi decisão | `docs/superpowers/specs/2026-07-27-laris-estado-inicial-design.md:13,21,53,59,60,103` |
| F-03 | o modelo q4 foi escolhido em 2026-07-11: 0,76 s contra 0,95 s por fala e cerca de 1,2 GB menos de memória residente que o f16; máquina não dita no comentário | `config.py:29-32` |
| F-04 | a limpeza de ruído (DeepFilterNet, com torch) carrega no primeiro uso, fica para sempre e roda sobre a gravação inteira depois de soltar a tecla; desligada, o ditado por tecla não carrega o torch | `audio_capture.py:17,20-52,55-82,142-143` |
| F-05 | a tela tem "Redução de ruído" Ligada/Desligada e "Salvar ditado", que reinicia o motor; o arquivo salvo vence o padrão do código | `apps/tray/index.html`; `apps/tray/src-tauri/src/commands.rs` (`save_laris_settings`); `config.py:9-10,27` |
| F-06 | a chamada da transcrição não limita nem limpa a reserva do MLX, e nada no arquivo lê memória | `transcriber.py:46-87` |
| F-07 | `set_cache_limit`: "The cache limit defaults to the memory limit."; `clear_cache`: "After calling this, get_cache_memory() should return 0."; `get_cache_memory`: "includes memory not currently used that has not been returned to the system allocator." | MLX 0.33.0, `https://ml-explore.github.io/mlx/build/html/python/_autosummary/mlx.core.set_cache_limit.html`, `.clear_cache.html`, `.get_cache_memory.html` |
| F-08 | o limite padrão da reserva é o menor entre 1,5x a memória recomendada para a GPU e 95% da RAM | `ml-explore/mlx`, `mlx/backend/metal/allocator.cpp` em 5d2cf7d |
| F-09 | `ModelHolder` prende o modelo no processo; não há função para soltar; o áudio é sempre completado até 30 s | `ml-explore/mlx-examples`, `whisper/mlx_whisper/transcribe.py` em 796f5b5 (ramo principal, talvez não seja a versão instalada) |
| F-10 | "the 'Memory' column in Activity Monitor.app [...] report values from the process footprint ledger"; root só é preciso para processos de outros usuários | manual `footprint(1)`, texto da Apple de 2022-04-15 num espelho: `https://keith.github.io/xcode-man-pages/footprint.1.html` |
| F-11 | posição dos campos de memória na estrutura `rusage_info_v4` | `apple-oss-distributions/xnu`, `bsd/sys/resource.h` em f6217f8 |
| F-12 | o orb é outro processo Python com página web; `hide` só tira a janela da frente; se o processo acabou, o próximo `show` abre outro; com o canal fechado, ele sai sozinho | `overlay.py:21-50`; `overlay_app.py:66-67,133` e `read_stdin` |
| F-13 | antes de colar, roda `pbpaste` e `pbcopy`; depois, espera 0,3 s e devolve a área de transferência | `dictation.py:10,37-90` |
| F-14 | o texto ditado é impresso pelo motor, e o tray grava essa saída em `~/.config/voice-at/laris.log`, com uma geração anterior | `daemon.py:131,253,291`; `apps/tray/src-tauri/src/lib.rs:518`; `redirect_log` em `apps/tray/src-tauri/src/laris.rs` |
| F-15 | o tray abre `.venv/bin/python -u -m laris` na pasta do laris: a do build, se tiver `.venv`, senão `~/code/voxis/packages/laris`; `tray.json` pode trocar | `apps/tray/src-tauri/src/laris.rs:99-109`; `settings.rs:49-65` |
| F-16 | a instalação é `python3.11 -m venv .venv` e `pip install -e .` | `packages/laris/scripts/install.sh`; `docs/INSTALL.md:27-37` |
| F-17 | roda em push no master, em PR e por disparo manual; os testes do laris rodam em ubuntu-24.04 com Python 3.12 | `.github/workflows/linux.yml:3-42` |
| F-18 | `GrantMic.app` está no `.gitignore`, é gerado por `build-mic-helper.sh` antes do build, e é recurso exigido; tudo entrou em 48f0b38; o `cargo test` vem antes | `apps/tray/src-tauri/tauri.conf.json:9,29,31`; `.github/workflows/tray-build.yml:41-47` |
| F-19 | recurso ausente dá erro ("resource path `{0}` doesn't exist") | `tauri-apps/tauri`, `crates/tauri-utils/src/resources.rs` em 3da5856 (ramo principal) |
| F-20 | há testes de rota, ordem de partida, tecla, colagem, gravação e transcrição | `packages/laris/tests/` |
| F-21 | "is DeepFilterNet worth its 17% of per-utterance latency?", em aberto | `docs/BACKLOG.md:138-141` |
| F-22 | a fila de eventos do orb não tem limite e recebe cerca de 25 por segundo enquanto grava | `daemon.py:67-79,168`; `server.py:98-99` |
| F-23 | o Monitor de Atividade mostra também pressão de memória, comprimida e troca com o disco | `https://support.apple.com/guide/activity-monitor/view-memory-usage-actmntr1004/mac` |
| F-24 | `time.monotonic`: "The reference point of the returned value is undefined, so that only the difference between the results of two calls is valid." | `https://docs.python.org/3/library/time.html` |
| F-25 | o limite de gravação é 30 s | `config.py:19` |
| F-26 | o App do OpenBot recebe HTTP 403 ao disparar workflow neste repo (registro de 2026-12-24); o job do macOS falhou no ramo do Windows por falta do `GrantMic.app` | `../20261224-voxis-windows-latencia/STATE.md` |
| F-27 | processar uma reunião carrega outra cópia do modelo, no processo do miris | `packages/miris/miris/pipeline.py:45-58` |
| F-28 | um ditado que começa com "abre", "abrir", "fecha", "fechar", "encerra" ou "encerrar" vai para o fluxo de comando e não é colado; com o painel ligado, pode abrir ou encerrar uma sessão. A terceira frase da lista começa com "Abre" | `daemon.py:55-61`; `phrase_matching.py` (`OPEN_VERBS`, `CLOSE_VERBS`); `state_machine.py` (`handle_utterance`); `scripts/stt_bench/voice-phrases.tsv`; lido em 2026-12-26 |
