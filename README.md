# Baritone Orchestrator

App desktop escrito **100% em Rust** (workspace Cargo: `crates/core` + `crates/app`, janela nativa
`egui`/`eframe` + `wgpu`; sem Tauri, Node/npm/Vite, WebView ou JavaScript) que transforma o
[Baritone](https://github.com/cabaletta/baritone) — mod de pathfinding do Minecraft — de uma
ferramenta controlada por comando de chat em um sistema orquestrado externamente, com:

- **Visualização própria** do mundo que o bot já explorou, renderizada fora do jogo
- **Fila de instruções** que o bot executa em sequência/prioridade (explorar, minerar, construir,
  buscar item em baú)
- **Editor de schematic** onde desenhar/importar uma build já *é* a instrução, estilo WorldEdit
- **Índice de armazenamento**: baús mapeados e catalogados, com totais agregados por item

O bot é "burro" — só executa instruções literais — mas confiável. O app é o "cérebro" que decide o
quê, quando e em que ordem. Ver [`docs/SPEC.md`](docs/SPEC.md) para a especificação completa da
arquitetura e [`docs/CHANGELOG.md`](docs/CHANGELOG.md) para o histórico de mudanças; o índice da
documentação (com as referências externas oficiais) está em [`docs/README.md`](docs/README.md).

> **Status: app 100% Rust — etapa 4 (backend + viewer 3D wgpu + editor + nuvens/modelos reais).** O
> novo app nativo já compila e roda só com Cargo (`cargo run -p baritone-orchestrator`): shell/rail,
> HUD de vitais, painel de mobs, fila executando `travel_to`/`explore` de verdade, armazém, Config
> persistida, aba Jogar (CurseForge/Java/instâncias/mundos/abrir/prévia) e a paleta com os ícones
> reais do atlas do client jar local. O **viewer 3D é nativo em `wgpu`**: chunks reais com texturas
> do jar local, modelos de bloco assados, luz/tints de bioma, água/lava animadas, céu com ciclo
> dia/noite, **nuvens vanilla** (padrão 12×12×4 do `clouds.png`, deriva/altura/cor dia-noite e fade
> ao atravessar a camada), névoa, câmera orbit/pan/zoom/voo, clique no terreno com popup que
> enfileira "Ir para"/"Explorar daqui", marcadores das instruções, **modelo real do jogador** com a
> skin enviada pelo addon (wide/slim, camadas de sobreposição e caminhada) e **modelos reais dos
> mobs suportados** (zumbi/bebê, esqueleto, creeper, aranha, vaca/bebê, porco/bebê, ovelha com lã
> tingida pela cor real, galinha/bebê) com animação e rótulos projetados (hostil em vermelho); o
> **editor de schematic** usa o mesmo renderizador wgpu com ferramentas Selecionar/Colocar/Quebrar,
> região por dois cliques ou arrasto, ghosts âmbar, hover teal e Aplicar que gera Mine/Build na
> fila. Falta só a limpeza final (remover o frontend TypeScript/Tauri legado e atualizar docs). O
> frontend TypeScript/Vite/Three.js e a casca Tauri antigos continuam no repositório **só como
> referência** dessa portagem e serão removidos no fim — o app novo não depende de `npm`/`node`. Ver
> "O que falta" abaixo.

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
O frontend nativo fica em `crates/app/src/` (`app.rs`, `views.rs`, `theme.rs`, `palette.rs`,
`renderer.rs`, `mesher.rs`, `block_models.rs`, `models.rs`); o viewer 3D e o editor já renderizam
terreno/fluidos/modelos de bloco, nuvens, modelo do jogador e mobs, além de ghosts/seleção em wgpu.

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
cargo test --workspace               # testes do core (inclui atlas: pula se não houver jar local)
```

O frontend TypeScript/Tauri antigo (legado, só como referência até a portagem do viewer 3D):

```bash
npm install
npm run app      # = tauri dev (legado)
npm run build    # tsc --noEmit + vite build (legado)
```

No Linux, se o ícone não aparecer na barra de tarefas em modo dev, rode
`scripts/install-desktop-linux.sh` uma vez.

## O que falta (honesto, sem maquiar)

- **Limpeza final (etapa 5)** — o viewer/editor já tem paridade funcional em Rust puro (`wgpu`,
  modelos reais de jogador/mobs, nuvens, etc.), mas o código Three.js/Tauri legado em `src/`/
  `src-tauri/`/`index.html`/`package.json` e a documentação que ainda descreve essa casca antiga
  precisam ser removidos/atualizados no fim.
- **Baús e instruções além de `travel_to`/`explore`** — o addon já manda o chunk inteiro
  (`chunk_voxels`) e a fila já executa de verdade pelo canal reverso (o app manda `instruction`/
  `cancel` e recebe `instruction_status` com status e progresso); `StorageIndex` continua vazio (sem
  leitura de baú/`ContainerScreen`) e `Mine`/`Build`/`Craft`/`Smelt` ainda não têm executor no addon.
- **`SurvivalProcess` (reagir a ameaça) e simulação de `ContainerScreen`** — a **detecção** de mobs
  já existe (o addon varre as criaturas ao redor e manda `entities`; o viewer identifica cada uma),
  mas nenhuma decisão de lutar/fugir/levantar escudo, e crafting/fundição continuam só descritos em
  `docs/SPEC.md`.
- **Modelos de mobs limitados aos tipos suportados** — o viewer desenha os modelos reais de zumbi
  (afogado/husk e bebê), esqueleto (errante/wither/bogged), creeper, aranha (aranha da caverna em
  escala 0,7), vaca (bebê/mooshroom), porco (bebê), ovelha (lã tingida pela cor real; tosquiada sem
  sobreposição) e galinha (bebê) — com animação de caminhada e rótulos projetados; qualquer outra
  criatura (aldeões, peixes, cavalos, bosses...) fica só no rótulo, e ainda não há camada de
  equipamento/item na mão. As texturas vêm do jar local extraídas por `get_entity_textures`.
- **Terreno real com bloco real por posição** (greedy meshing, heightmap) — o viewer 3D
  (`src/viewer3d.ts`, Three.js/WebGL) renderiza os voxels reais do `chunk_voxels` em coordenadas
  reais, com uma textura por face extraída do jar local (`src-tauri/src/texture_atlas.rs`), tint de
  bioma real por coluna (grama/folhagem/água, resolvido pelo `BiomeColors` do client no addon) e os
  **modelos de verdade** dos blocos não-cúbicos assados do jar (`src-tauri/src/block_models.rs`:
  tocha, cogumelo, vitória-régia, flor, escada, cerca, grade...). O que falta é blocos de **mods**
  (caem no cubo), block entities (baú, texto de placa) e tint por energia (fio de redstone é vermelho
  fixo); o bioma é amostrado no topo da coluna (bloco subterrâneo usa o bioma da superfície). (O
  spec descreve esse renderer como wgpu nativo; aqui é WebGL dentro do próprio
  webview do app — decisão explícita pra evitar o risco de embutir uma superfície wgpu numa janela
  separada sem conseguir validar visualmente.)
- **Ingestão do `minecraft-data`** (itens/blocos/receitas) — os structs Rust (`Item`, `Block`,
  `Recipe`, `IngredientRef`) já existem em `src-tauri/src/items.rs`, incluindo a função
  `fits_inventory_2x2`, mas nada os popula ainda. (Diferente do atlas de texturas, que já lê o jar
  local de verdade — isso aqui ainda não foi implementado.)
- **Editor de schematic** — a base funciona (paleta visual com texturas reais, seleção de região,
  colocar/quebrar em ghost, diff contra o mundo real → instrução na fila), mas faltam: inspetor de
  **blockstate** (escolher a variante de escada/eixo de tora/laje — o editor ainda trabalha só com o
  nome do bloco), import de `.litematic`,
  paleta vinda de um registro real de blocos (hoje é derivada dos nomes de textura do atlas) e
  executor de `Mine`/`Build` no addon (a instrução fica na fila) — ver `docs/CHANGELOG.md`.
- **Login Microsoft (servidores online)** — a aba Jogar abre o jogo em **sessão offline**: mundos
  singleplayer entram normalmente, mas servidor com `online-mode` recusa. Login com device code (e
  token salvo) ainda não existe; o app não lê o token do CurseForge de propósito.
- **Detecção limitada ao CurseForge** — a aba Jogar procura a instalação do CurseForge (padrão
  `~/Documents/curseforge/minecraft`, configurável); outros launchers (Prism, Modrinth App, oficial)
  não são detectados ainda.
- **Persistência** do `StorageIndex` (hoje só em memória) — o **mundo explorado** já é salvo em
  disco (`world.log`, gravado chunk a chunk; `world.json` com a versão do jogo e a última posição do
  bot) e reaparece com o jogo fechado (ver `src-tauri/src/world_store.rs`). O viewer desenha uma
  **janela** desse mundo ao redor do bot/câmera (o resto fica no disco e volta quando você chega
  perto) — é o que mantém o fps estável por mais que você explore.

## Estrutura do repositório

- `crates/core/src/` — backend Rust puro executado direto pela UI (sem IPC): `lib.rs` (`AppCore` +
  tarefas de fundo), `world_cache.rs`, `world_store.rs`, `addon_socket.rs`, `instructions.rs`,
  `schematic.rs`, `settings.rs`, `texture_atlas.rs`, `block_models.rs`, `minecraft_launch.rs`...
- `crates/app/src/` — frontend nativo Rust (`egui`/`eframe` + `wgpu`): `main.rs`, `app.rs`
  (polling/estado/streaming de chunks), `views.rs` (rail + seis views), `theme.rs` (tokens visuais),
  `palette.rs` (atlas + ícones da paleta), `renderer.rs` (viewer 3D wgpu: câmera, céu, névoa,
  overlays), `mesher.rs` (malhas de chunk, luz, fluidos, picking) e `block_models.rs` (decoder de
  modelos assados).
- `src/` e `src-tauri/` — frontend TypeScript/Three.js e casca Tauri **legados**, mantidos só como
  referência para a portagem do renderizador 3D até a limpeza final (não adicione features aqui).
- `mod-addon/` — addon Java real (NeoForge), ver [`mod-addon/README.md`](mod-addon/README.md).
- `docs/README.md` — índice da documentação, incluindo as referências externas oficiais.
- `docs/PROTOCOL.md` — socket app ↔ addon: mensagens e formato binário do `chunk_voxels`.
- `docs/CONFIG.md` — aba Config: campos, faixas aceitas e padrões.
- `docs/CHANGELOG.md` — histórico de mudanças voltado ao usuário.
- `docs/SPEC.md` — especificação completa da arquitetura e do produto.
- `docs/mockup-visao-principal.html` — mockup original da UI (referência visual, não doc técnica).
