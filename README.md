# Baritone Orchestrator

App desktop escrito **100% em Rust** (workspace Cargo: `crates/core` + `crates/app`, janela nativa
`egui`/`eframe` + `wgpu`; sem Tauri, Node/npm/Vite, WebView ou JavaScript) que transforma o
[Baritone](https://github.com/cabaletta/baritone) — mod de pathfinding do Minecraft — de uma
ferramenta controlada por comando de chat em um sistema orquestrado externamente, com:

- **Visualização 3D própria** do mundo que o bot já explorou, renderizada fora do jogo
- **Fila de instruções** que o bot executa em sequência/prioridade (explorar, minerar, construir,
  buscar item em baú)
- **Editor de schematic** onde desenhar/importar uma build já *é* a instrução, estilo WorldEdit
- **Índice de armazenamento**: baús mapeados e catalogados, com totais agregados por item

O bot é "burro" — só executa instruções literais — mas confiável. O app é o "cérebro" que decide o
quê, quando e em que ordem. Ver [`docs/SPEC.md`](docs/SPEC.md) para a especificação completa da
arquitetura e [`docs/CHANGELOG.md`](docs/CHANGELOG.md) para o histórico de mudanças; o índice da
documentação (com as referências externas oficiais) está em [`docs/README.md`](docs/README.md).

> **Status: app 100% Rust concluído (backend + viewer 3D wgpu + editor + nuvens/modelos reais).**
> Compila e roda só com Cargo (`cargo run -p baritone-orchestrator`), sem `npm`/`node`: shell/rail,
> HUD de vitais, painel de mobs, fila executando `travel_to`/`explore` de verdade, armazém, Config
> persistida, aba Jogar (CurseForge/Java/instâncias/mundos/abrir/prévia) e paleta com os ícones
> reais do atlas do client jar local. O **viewer 3D é nativo em `wgpu`**: chunks reais com texturas
> do jar local, modelos de bloco assados, luz/tints de bioma, água/lava animadas, céu com ciclo
> dia/noite, **nuvens vanilla** (`clouds.png` do jar local: padrão 12×12×4 blocos, altura 192,33,
> deriva de 0,6 bloco/s, cor dia/noite e fade ao atravessar a camada), névoa, câmera orbit/pan/zoom/
> voo, clique no terreno com popup que enfileira "Ir para"/"Explorar daqui", marcadores das
> instruções, **modelo real do jogador** com a skin enviada pelo addon (variantes wide/slim, camadas
> de sobreposição e caminhada) e **modelos reais dos mobs suportados** (zumbi e bebê, esqueleto,
> creeper, aranha, vaca/bebê, porco/bebê, ovelha com lã tingida pela cor real, galinha/bebê) com
> animação e rótulos projetados em PT-BR. O **editor de schematic** usa o mesmo renderizador com
> ferramentas Selecionar/Colocar/Quebrar, região por dois cliques ou arrasto, ghosts âmbar, hover
> teal e Aplicar que gera `mine`/`build` reais na fila. O frontend TypeScript/Tauri legado foi
> removido; o app não depende de `npm`/`node`. Ver "O que falta" abaixo.

## Arquitetura

```
Minecraft (Baritone, mod já pronto)
        ↓ consumido via IBaritone
Addon Java (mod-addon/ — NeoForge, real)                    App Rust nativo (crates/core + crates/app)
├─ chama baritone.api (pathing, build, explore)             ├─ WorldCache (crates/core/src/world_cache.rs)
├─ implementa processos próprios (Survival, etc.)           ├─ StorageIndex (crates/core/src/storage_index.rs)
├─ escuta eventos de chunk/bloco/baú                   ←──→ ├─ Fila de instruções (crates/core/src/instructions.rs)
├─ executa instruções recebidas                             ├─ Itens/blocos/receitas (crates/core/src/items.rs)
└─ reporta posição/progresso/vitais ────────────┐            └─ Vitais/ameaças (crates/core/src/vitals.rs)
                                                 ↓
                         socket TCP local 127.0.0.1:31173 (crates/core/src/addon_socket.rs)
                         manda vitais, posição + rotação, skin do jogador, mobs ao redor e o chunk
                         em voxels; recebe instruções/cancelamento — baú ainda não trafega
```

O frontend nativo fica em `crates/app/src/` (`main.rs`, `app.rs`, `views.rs`, `theme.rs`,
`palette.rs`, `renderer.rs`, `mesher.rs`, `block_models.rs`, `models.rs`); o viewer 3D e o editor
renderizam terreno/fluidos/modelos de bloco, nuvens, jogador e mobs, além de ghosts/seleção em
wgpu.

## Identidade visual

Ferramenta técnica de desenvolvedor — escura, precisa, sem enfeite. Ver `docs/SPEC.md`, seção
"Identidade visual", para a tabela completa de tokens. Resumo:

| Token | Hex | Uso |
|---|---|---|
| Fundo base | `#0a0c0f` | Viewer, fundo geral |
| Painel | `#101317` / `#14181d` | Sidebars, cards |
| Accent âmbar | `#f2b155` | Ações primárias, instrução planejada |
| Accent teal | `#5eead4` | Posição do bot, progresso |
| Sucesso | `#4ade80` | Conectado, concluído |

Tipografia: **IBM Plex Sans** (UI) + **IBM Plex Mono** (dados/coordenadas).

## Rodando localmente

```bash
cargo run -p baritone-orchestrator   # app nativo completo (Rust puro, sem npm/node)
cargo check --workspace
cargo test --workspace               # core + app (atlas/entidades: pula se não houver jar local)
```

O app lê o client jar que já estiver instalado em `~/.minecraft/versions/<versão>/` (nunca baixa
nada da Mojang) e guarda os caches derivados em `crates/core/.cache/` (fora do git).

## O que falta (honesto, sem maquiar)

- **Sem dados de baú/inventário** — `chunk_voxels` carrega o terreno, mas não block entities, e
  não há simulação de `ContainerScreen`: `StorageIndex` continua vazio (e só em memória, sem
  persistência entre reinícios). `items.rs` tem os structs (`Item`, `Block`, `Recipe`...) mas nada
  os popula ainda (sem ingestão de `minecraft-data`).
- **Chunks são um snapshot, não um mundo vivo** — `chunk_voxels` é o chunk como estava quando o
  client carregou; blocos minerados/colocados depois não são reenviados, e blocos de entidade
  (baú, placa, estandarte) não são desenhados. Não existe canal de delta por bloco.
- **Instruções cobrem `travel_to`/`explore`/`mine`/`build`** — o canal reverso funciona de ponta a
  ponta e `Mine`/`Build` do editor executam pelo `IBuilderProcess` do addon; `FetchFromChest`/
  `Craft`/`Smelt` ainda não têm executor no addon e o compositor da UI só cria `travel_to`/`explore`.
- **Sem `SurvivalProcess`/reação a ameaças** — o addon varre os mobs ao redor e manda `entities`,
  o viewer desenha os modelos suportados e rotula o resto, mas nada luta/foge/levanta escudo; a
  simulação de `ContainerScreen` para crafting/fundição continua só no spec.
- **Modelos de mobs limitados aos tipos suportados** — zumbi (afogado/husk e bebê), esqueleto
  (errante/wither/bogged), creeper, aranha (aranha da caverna em escala 0,7), vaca (bebê/
  mooshroom), porco (bebê), ovelha (com lã tingida pela cor real; tosquiada sem sobreposição) e
  galinha (bebê) têm geometria/animação/textura do jar local; qualquer outra criatura fica só no
  rótulo. Sem camada de equipamento/item na mão, sem animação de dano/morte, e variantes de clima
  usam a textura temperada.
- **Nuvens com altura fixa do overworld e fade do viewer** — altura sempre 192,33 (o addon não
  manda a dimensão) e o fade/fog usam a névoa da cena do viewer, não o fog de 2048 blocos do jogo;
  a camada some quando a câmera chega perto/atravessa a altura para não tampar o terreno.
- **Tint de bioma é real, mas por coluna (superfície)** — o addon resolve grama/folhagem/água com o
  `BiomeColors` do client no topo de cada coluna; blocos subterrâneos usam o bioma da superfície,
  não há cor de céu/fog por bioma e tint por energia é aproximado (redstone vermelho fixo).
- **Modelos de bloco vêm do jar vanilla** — blocos de mods (ou modelos não resolvidos) caem no cubo
  cheio; texturas 32×32 estáticas que o atlas pula viram branco tingido naquelas faces.
- **Aba Jogar: lançamento offline, só CurseForge** — `minecraft_launch.rs` monta a linha de comando
  dos JSONs de versão já instalados e abre o jogo com `--accessToken 0` (UUID fixo): singleplayer
  entra, servidor com `online-mode` recusa; login Microsoft fica pra depois e o token do CurseForge
  não é lido. A detecção cobre a instalação do CurseForge (`~/Documents/curseforge/minecraft`,
  configurável); outros launchers não.
- **Cache de mundo global** — um único `world.log` por app mistura chunks de servidores/mundos
  diferentes (sem separação por mundo).
- **Viewer desenha uma janela limitada do mundo explorado** — `sweepChunkWindow` esconde/descarta
  chunks além de `keepRadiusChunks` (segue o fog da Config, teto de 26 chunks) ao redor do bot e do
  alvo da câmera, com `fog_far` limitado a 400 blocos; o resto fica no disco e volta quando o
  bot/câmera retorna.
- **Editor de schematic em nomes de bloco** — sem seletor de blockstate/variante (escada/laje/tora
  viram o bloco simples), sem import de `.litematic`, e a paleta deriva nomes das texturas do atlas
  em vez de um registro real de blocos.

## Estrutura do repositório

- `crates/core/src/` — backend Rust puro executado direto pela UI (sem IPC): `lib.rs` (`AppCore` +
  tarefas de fundo), `world_cache.rs`, `world_store.rs`, `addon_socket.rs`, `instructions.rs`,
  `schematic.rs`, `settings.rs`, `storage_index.rs`, `items.rs`, `vitals.rs`, `time_estimate.rs`,
  `mobs.rs`, `player_skin.rs`, `texture_atlas.rs`, `block_models.rs`, `minecraft_launch.rs`.
- `crates/app/src/` — UI nativa Rust (`egui`/`eframe` + `wgpu`): `main.rs`, `app.rs`, `views.rs`,
  `theme.rs`, `palette.rs`, `renderer.rs`, `mesher.rs`, `block_models.rs`, `models.rs`.
- `mod-addon/` — addon Java NeoForge que roda dentro do Minecraft ao lado do Baritone (não faz
  parte do build Cargo; ver `mod-addon/README.md`).
- `docs/` — especificação, protocolo do socket, configuração, changelog e índice (`docs/README.md`).
- `scripts/` — ferramentas de coordenação multiagente (`scripts/agents`) e testes delas.
