# Executor de rodadas do experimento (TCC)

Ferramenta **privada do autor**: roda a bateria de perguntas no assistente de
verdade, grava cada teste e mostra tudo numa tela local. Fica atrás da feature
`experiment` e entra como um *example* do Cargo, então não vai para o app nem
para o instalador.

Todos os comandos rodam de `src-tauri/`:

```bash
cargo run --example experiment --features experiment -- --help
```

## Comandos

| comando | o que faz |
|---|---|
| `check --questions ARQ [--env ARQ]` | Validação prévia. Sem `--env`: formato, idioma e gabarito só-leitura. Com `--env`: executa cada gabarito duas vezes. Não chama a API. |
| `run --questions ARQ --env ARQ --dry-run` | Só informa quantos testes rodariam. |
| `run --questions ARQ --env ARQ [--out PASTA] [--only id,id]` | Rodada real. Pede para digitar o número de testes num terminal; não há opção que pule isso. |
| `run --units ARQ` | Só os testes de `ARQ`, uma chave por linha (`pergunta\|paradigma\|idioma\|modelo\|rN`, a do `units.jsonl`). |
| `run --redo-asked PASTA` | Só os testes daquela rodada em que o assistente perguntou ao usuário, nas perguntas com gabarito (o cenário B). |
| `run --ask-user clarify\|reply\|hint [--hints ARQ]` | A política de pergunta ao usuário no lugar da do ambiente; `hint` lê as dicas de `--hints` (padrão `experiment/dicas.toml`). |
| `resume PASTA [--redo-failed]` | Continua de onde parou, sem repetir. `--redo-failed` refaz os turnos que terminaram em `failed`. |
| `report PASTA` | Regrava `results.csv` e `summary.csv`. |
| `serve [--runs PASTA] [--port N]` | Abre a tela em `http://127.0.0.1:7878`. Só lê a pasta. |
| `demo [--delay-ms N] [--concurrency N]` | Rodada simulada num SQLite descartável, sem rede nem cota. Aceita `--redo-asked` e `--ask-user hint` (com as dicas da demonstração). |
| `redis-load [--datasets a,b]` | Carrega no Redis de teste os conjuntos do PostgreSQL de teste (o `db.sh up` roda sozinho). Apaga antes o banco do Redis de cada conjunto. |

`Ctrl+C` interrompe: os turnos em andamento são cancelados (não valem como
resultado) e o que já foi gravado fica. A pasta padrão das rodadas é
`experiment-runs/`, que se ignora sozinha no git.

**Rodar sem ninguém olhando.** Cada teste é gravado e sincronizado no disco ao
terminar, e a rodada se controla sozinha (`[run]` do ambiente):

| controle | o que faz | padrão |
|---|---|---|
| erros seguidos | teste que não abriu ou turno que falhou no meio pausa a rodada | 3 |
| pausa | espera e tenta de novo; na pausa seguinte ao limite, para | 10 min, 3 pausas |
| erro fatal | token, cota, modelo, prompt não registrado: para na hora | — |
| taxa de falhas | mais de 10% dos testes desta execução em `failed`, depois de 30 | 10% |
| teto de custo | um modelo passou do gasto em dólares, pelo custo que a API mede (conta as execuções anteriores) | sem teto |

O motivo da parada fica no `live.json` e na tela, e o processo sai com código
1, para um script avisar: `caffeinate -i ./experiment/x run || notifyq add "Rodada parou"`.
Depois, `resume PASTA --redo-failed` continua e refaz os turnos que falharam.

## Entradas

**Perguntas** (`questions.rs` tem o formato completo):

```toml
version = "2026-11"

[defaults.compare]
decimals = 2

[[question]]
id = "q001"
difficulty = "easy"
pt = "Quantos clientes existem no cadastro?"
en = "How many customers are there in the records?"
[question.gold.postgres]
query = "SELECT count(*) FROM customers"
[question.gold.mongodb]
query = '''{ "collection": "customers", "operation": "countDocuments" }'''

[[question]]
id = "q050"
difficulty = "hard"
pt = "Qual é a cor preferida de cada cliente?"
en = "What is each customer's favorite color?"
unanswerable = true   # o acerto é o turno pedir esclarecimento
```

O gabarito é escrito na linguagem que o assistente gera para o banco (SQL, a
operação do Mongo, o plano do Redis) e passa pelo guard do assistente: escrita
é recusada. O idioma de cada texto é conferido pelo detector do app.

**Redis com os dados do PostgreSQL.** O BIRD não existe em Redis: o
`redis-load` copia cada tabela do PostgreSQL de teste para o Redis, um
conjunto por banco numerado (`datasets` em `[database.redis]`), e confere que
cada tabela tem as mesmas linhas nos dois. O modelo das chaves está em
`redis_load.rs`: `t:<id>` (hash da linha), `t:ids` (set dos ids),
`idx:t:<coluna>:<valor>` (set, nas chaves estrangeiras e colunas categóricas)
e `idx:t:<coluna>` (zset, nas numéricas e de data), com índices só em tabelas
de até 100 mil linhas. Como os dados são os mesmos, o gabarito do Redis pode
usar o resultado do PostgreSQL:

```toml
[question.gold.redis]
same_as = "postgres"   # na tela de cadastro: @postgres
```

A saída de um `foreach` do Redis sempre começa pela coluna do item, então o
gabarito do Redis aceita colunas a mais (`extra_columns = "allow"`), salvo se
a pergunta ou o gabarito disserem outra coisa.

**Ambiente** (`config.rs`):

```toml
[api]
invite_env = "OCTAPUS_E2E_INVITE"   # o NOME da variável, nunca o valor
models = ["modelo-a", "modelo-b"]   # ids dos modelos na API

[run]
repetitions = 3
seed = 42
concurrency = 1                     # padrão: sequencial
ask_user = "clarify"                # ou "reply" + ask_user_reply = { pt = "...", en = "..." }, ou "hint" 
mongo_sample_values = false
row_limit = 200                     # a página do app

[database.postgres]
host = "localhost"
username = "postgres"
password_env = "OCTAPUS_EXPERIMENT_PG_PASSWORD"
database = "loja"

[database.mongodb]
uri_env = "OCTAPUS_EXPERIMENT_MONGO_URI"
database = "loja"

[database.redis]
host = "localhost"
port = 6380
database = "2"
```

Senha, token, convite e URI nunca ficam no arquivo. Para não definir as
variáveis a cada terminal, ponha em `experiment/.env` (fora do git), que o
`./experiment/x` lê: `OCTAPUS_ASSISTANT_URL=...` e `OCTAPUS_EXPERIMENT_INVITE=...`,
uma por linha. A API é a de
`OCTAPUS_ASSISTANT_URL`, como no app (ou `url` em `[api]`). O participante
precisa estar no modo de escolha livre de modelo, para a rodada fixar o modelo
de cada teste.

**Pergunta ao usuário** (`ask_user`). O assistente pode perguntar algo ao
usuário no meio do turno; a política diz o que o "usuário" faz:

| política | o que acontece |
|---|---|
| `clarify` | ninguém responde: o turno encerra como esclarecimento (padrão) |
| `reply` | responde com o texto fixo de `ask_user_reply`, no idioma do teste |
| `hint` | responde com a dica da pergunta (a `evidence` do BIRD), no idioma e no paradigma do teste |

Na `reply` e na `hint`, se o modelo perguntar de novo no mesmo turno recebe a
mesma resposta (o limite de perguntas por turno do app continua valendo). A
resposta enviada fica em `askedUser[].reply` de cada teste; a política, a
versão e o SHA-256 do arquivo de dicas (e o arquivo inteiro, para a retomada)
ficam no `manifest.json`. Pergunta sem resposta possível não tem dica:
ninguém responde.

**Dicas** (`experiment/dicas.toml`, formato em `hints.rs`): a `evidence` do
BIRD em `en`/`pt` vale para o PostgreSQL e o Redis (o Redis tem as colunas do
PostgreSQL); `[hint.mongodb]` traz a `mongodb_evidence` do AptMQL-Bench
(`from = "evidence"` quando ela falta). O `en` é o texto do benchmark como
está; o `pt` é a tradução, com nomes de tabela, coluna e campo, valores, números
e fórmulas literais. Com a política `hint`, a rodada não começa se algum teste
com gabarito não tiver dica para o seu paradigma.

### Cenário B: refazer só os testes que perguntaram

Na rodada A (`ask_user = "clarify"`), um teste que perguntou ao usuário
terminou como esclarecimento, o que é erro numa pergunta com gabarito. O
cenário B refaz do zero só esses testes, respondendo com a dica:

```bash
# quantos testes e quais ficam de fora (sem dica no benchmark); nada roda
./experiment/x run --redo-asked experiment/runs/<A> --ask-user hint --dry-run
# a rodada real (pede para digitar o número de testes)
./experiment/x run --redo-asked experiment/runs/<A> --ask-user hint
# a análise: A com os testes refeitos no lugar → <B>/analise_b.json
python3 experiment/analisar.py experiment/runs/<A> --cenario-b experiment/runs/<B>
```

- Os escolhidos são os testes de `<A>/units.jsonl` com `askedUser` não vazio
  em pergunta com gabarito; com a política `hint`, os sem dica para o
  paradigma ficam de fora (a lista sai na tela).
- `<A>` precisa ser do mesmo conjunto de perguntas (SHA-256) e da mesma
  semente do ambiente: a chave dos testes é a mesma e a ordem entre os
  escolhidos é a do plano completo. `--units ARQ` faz o mesmo com uma lista
  de chaves escrita à mão.
- O manifesto da rodada B grava `selectedUnits`, `redoOf` (a rodada A) e as
  dicas; `resume` continua com a mesma escolha e política.

## Como um teste roda

Cada unidade (pergunta, idioma, modelo, paradigma, repetição) abre uma conversa
nova, com o modelo do teste, e chama o `turn::run_turn` do app com a execução
automática ligada. As portas do turno são embrulhadas só para anotar; nada do
assistente foi alterado. A ordem é em blocos (uma pergunta com todas as suas
condições embaralhadas), reproduzível pela semente.

## Veredito

Compara o **resultado** obtido com o do gabarito, nunca o texto da consulta.
Regras, com padrão no arquivo e ajuste por pergunta ou por gabarito
(`compare = { ... }`):

| regra | valores | padrão |
|---|---|---|
| `order` | `ignore` (multiconjunto), `strict` (mesma sequência) | `ignore` |
| `columns` | `any` (pareia por conteúdo, ignora nomes), `position`, `name` | `any` |
| `extra_columns` | `forbid`, `allow` (faltar coluna sempre reprova) | `forbid` |
| `decimals` | casas no arredondamento de números | `4` |
| `null_equals_empty` | nulo igual a texto vazio | `false` |
| `truncated` | `fail`, `subset` (obtido cortado pela página) | `fail` |

- Pergunta sem resposta possível: acerto = o turno terminar em esclarecimento.
- **Acerto na primeira tentativa** = acertou sem nenhuma correção. **Acerto
  final** = acertou ao fim do turno. Os dois ficam gravados.
- **Correspondência exata**: só PostgreSQL. Igualdade da sequência de tokens,
  sem contar espaços, comentários, `;` final e caixa de palavras-chave e de
  identificadores sem aspas. Não entra no veredito.

## O que a rodada grava

| arquivo | conteúdo |
|---|---|
| `manifest.json` | versão do app, commit, versão e hash de cada prompt, modelos, semente, política de pergunta ao usuário, valores de exemplo do MongoDB, o conjunto de perguntas e o ambiente como foram lidos |
| `gold.json` | o resultado esperado de cada gabarito |
| `units.jsonl` | um teste concluído por linha: estado final, tempo total do turno, cada tentativa (consulta, etapa e classe de falha, veredito, linhas, tempos, tokens, id na API) |
| `discarded.jsonl` | testes que não abriram ou foram interrompidos |
| `live.json` | o andamento agora |
| `results.csv` | formato longo, um teste por linha; pareie por `question_id` + `repetition` |
| `summary.csv` | por paradigma, modelo e idioma: acurácia na 1ª tentativa e final, consultas inválidas, tempos, correspondência exata |

**Consultas inválidas** = das tentativas que geraram consulta, as que não
rodaram até o fim (guard, preflight ou execução). Saída fora do contrato é
contada à parte (`invalid_outputs`).

## Regras que não mudam

- **Só leitura**: tudo que toca um banco passa pelo guard e pelo executor
  só-leitura do assistente, inclusive o gabarito.
- **Log sem conteúdo**: pelo log do projeto (`--verbose`) só ids, contagens e
  códigos. Pergunta e consulta ficam só nos arquivos da rodada.
- **A tela só observa**: `GET` em `127.0.0.1`, sem rota que escreva.

## Testes

```bash
cargo test --features experiment --lib experiment
```

Sem rede: comparador, carregador de perguntas, plano, retomada, política de
pergunta ao usuário e o fluxo completo com modelo e registro simulados. Os que
dependem do ambiente real são `#[ignore]` (ver o fim de `tests.rs`):
`e2e_gold` só lê os bancos; `e2e_real` roda três turnos na API e gasta cota.

## Depois do merge da `feat/core-cli`

`setup.rs` é uma cópia dos auxiliares do `assistant_turn_ask`, que na `main`
são privados em `commands/assistant.rs`. A `feat/core-cli` já os moveu para
`assistant/setup.rs`: depois do merge, apague `setup.rs` e use o módulo de lá.
O lugar natural da ferramenta passa a ser um crate próprio no workspace
(`crates/octapus-experiment`), sem o Tauri.
