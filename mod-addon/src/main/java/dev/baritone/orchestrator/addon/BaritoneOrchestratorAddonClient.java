package dev.baritone.orchestrator.addon;

import baritone.api.BaritoneAPI;
import baritone.api.IBaritone;
import baritone.api.pathing.goals.Goal;
import baritone.api.pathing.goals.GoalXZ;
import baritone.api.utils.BetterBlockPos;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.mojang.blaze3d.platform.NativeImage;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.client.renderer.BiomeColors;
import net.minecraft.client.renderer.texture.AbstractTexture;
import net.minecraft.client.renderer.texture.DynamicTexture;
import net.minecraft.core.BlockPos;
import net.minecraft.core.SectionPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.MobCategory;
import net.minecraft.world.entity.NeutralMob;
import net.minecraft.world.entity.animal.Animal;
import net.minecraft.world.entity.animal.golem.AbstractGolem;
import net.minecraft.world.entity.animal.sheep.Sheep;
import net.minecraft.world.entity.monster.Enemy;
import net.minecraft.world.entity.npc.villager.AbstractVillager;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.PlayerSkin;
import net.minecraft.world.food.FoodData;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.level.block.MultifaceBlock;
import net.minecraft.world.level.block.VineBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.DataLayer;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.material.FluidState;
import net.neoforged.api.distmarker.Dist;
import net.neoforged.bus.api.SubscribeEvent;
import net.neoforged.fml.common.EventBusSubscriber;
import net.neoforged.neoforge.client.event.ClientTickEvent;
import net.neoforged.neoforge.event.level.ChunkEvent;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Base64;
import java.util.Comparator;
import java.util.Deque;
import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Queue;
import java.util.Set;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.zip.Deflater;

/**
 * Client-only bridge: reads the local player's vitals and position through
 * the Baritone API (proving the {@code baritone.api} dependency resolves and
 * works at runtime, not just at compile time) and streams them as
 * newline-delimited JSON to the Rust app's local socket. Protocol is
 * documented in {@code crates/core/src/addon_socket.rs} (Rust side) and
 * {@code docs/PROTOCOL.md}.
 *
 * <p>Besides vitals/position it also streams the <b>whole chunk</b> when the
 * client loads one ({@code chunk_voxels}): every non-empty 16×16×16 section
 * serialized as palette + indices, plus the per-column biome tints (grass,
 * foliage and water colors resolved with the client's own
 * {@link BiomeColors}), deflated and base64. See
 * {@code crates/core/src/world_cache.rs} for the exact binary layout. This is
 * still intentionally small — block updates after load, chest contents and
 * threat detection are not sent yet (see {@code docs/CHANGELOG.md}).
 */
@EventBusSubscriber(modid = BaritoneOrchestratorAddon.MODID, value = Dist.CLIENT)
public class BaritoneOrchestratorAddonClient {

    static final String HOST = BaritoneOrchestratorAddon.SOCKET_HOST;
    static final int PORT = BaritoneOrchestratorAddon.SOCKET_PORT;

    private static final int VITALS_INTERVAL_TICKS = 20; // once a second
    private static final int POSITION_INTERVAL_TICKS = 5; // 4x a second
    private static final int MOB_SCAN_INTERVAL_TICKS = 5; // 4x a second, same as position
    /** Raio da varredura de mobs em blocos e teto de entidades por mensagem —
     *  um mob farm não pode transformar o snapshot num payload gigante. */
    private static final double MOB_SCAN_RADIUS = 32.0;
    private static final int MAX_MOBS = 64;
    private static final int RECONNECT_BACKOFF_MS = 5000;
    private static final String HELLO_MESSAGE =
            "{\"type\":\"hello\",\"addon_version\":\"0.1.0\",\"baritone_version\":\"1.20.0\",\"mc_version\":\"26.3\"}";

    // Layout do payload binário de `chunk_voxels` — precisa bater com
    // `decode_voxels` em crates/core/src/world_cache.rs (formato 5):
    //   u8 versão | u8 nº de seções
    //   por seção: i8 Y da seção | u16 tamanho da paleta
    //              por entrada: u16 tamanho do nome | bytes UTF-8 | u8 flags |
    //                           u8 nível do fluido | u16 tamanho das props |
    //                           bytes UTF-8 (props do blockstate)
    //              u16[4096] índices (x + z*16 + y*256)
    //              u8[4096] luz (x + z*16 + y*256; nibble baixo = bloco, alto = céu)
    //   u8 tem_tints | 256×3 bytes de grama, 256×3 de folhagem e 256×3 de água
    //              (colunas x + z*16; v4 = sem props, v3 = sem luz, v2 = sem
    //               tints nem luz, todos ainda aceitos na leitura)
    private static final byte VOXEL_FORMAT_VERSION = 5;
    private static final int VOXEL_FLAG_RENDER = 1;
    private static final int VOXEL_FLAG_OCCLUDES = 2;
    private static final int VOXEL_FLAG_FLUID = 4;
    private static final int SECTION_VOLUME = 4096; // 16×16×16
    /** Colunas de um chunk no payload de tints (16×16, ordem x + z*16). */
    private static final int TINT_COLUMNS = 256;

    private static Socket socket;
    private static OutputStream out;
    private static boolean helloSent;
    /** Identificador da textura + variante da última skin enviada — ver
     *  {@code sendPlayerSkinIfChanged}. `null` = nada enviado ainda (ou
     *  conexão nova: a skin precisa ser reenviada). */
    private static String lastSkinSignature;
    private static int ticksSinceLastVitals;
    private static int ticksSinceLastPosition;
    private static int ticksSinceLastMobScan;
    private static long nextReconnectAttemptMs;

    // Canal reverso (app → addon): linhas recebidas pela thread leitora e
    // drenadas na tick do cliente (a API do Baritone é de thread do cliente —
    // chamar `setGoalAndPath` da thread do socket seria corrida). A fila é
    // concorrente porque produtora e consumidora são threads diferentes.
    private static final Queue<String> pendingCommands = new ConcurrentLinkedQueue<>();
    private static final int ARRIVAL_RADIUS_BLOCKS = 1;
    /** Teto de waypoints por exploração — o app já limita o raio a 5000
     *  blocos; isso é a segunda barreira contra uma lista gigante. */
    private static final int MAX_EXPLORE_WAYPOINTS = 4000;
    /** Teto de blocos por `Mine`/`Build` — o app já limita a 50k por operação
     *  (`MAX_EDIT_VOLUME` no viewer); isso é a segunda barreira. */
    private static final int MAX_SCHEMATIC_BLOCKS = 60_000;
    /** Ticks de carência pro `BuilderProcess` ficar ativo antes de reportar
     *  falha — ele não ativa no mesmo tick em que `build()` é chamado. */
    private static final int SCHEMATIC_START_GRACE_TICKS = 60;

    // Instrução ativa hoje (só uma por vez — a fila do app despacha em
    // sequência). `activeInstructionId == null` = nada em execução.
    private static String activeInstructionId;
    private static String activeInstructionKind;
    private static double activeTargetX;
    private static double activeTargetZ;
    private static double activeInitialDistance;
    private static int ticksSinceLastInstructionStatus;
    /** `Mine`/`Build` rodam no `BuilderProcess`: `schematicStarted` diz se ele
     *  já ficou ativo (o status só fecha depois disso) e `schematicWaitTicks`
     *  conta a carência até reportar falha se nunca começar. */
    private static boolean schematicStarted;
    private static int schematicWaitTicks;

    /** Build no criativo: o Baritone exige os itens no inventário (`Missing
     *  materials`) e o inventário criativo normalmente não tem o bloco
     *  escolhido — o addon entrega os blocos por pacote criativo e só solta o
     *  `BuilderProcess` quando eles chegam (ou depois da carência). */
    private static final int CREATIVE_WAIT_TICKS = 20;
    private static OrchestratorSchematic pendingSchematic;
    private static BlockPos pendingSchematicOrigin;
    private static List<Item> pendingSchematicItems;
    private static int pendingSchematicTicks;

    /** Waypoints da exploração com raio/estilo (ver `buildExploreWaypoints`):
     *  "círculos" e "zigue-zague" são uma sequência de Goals que este addon
     *  percorre, porque o Baritone só tem `explore(origem)` sem forma definida. */
    private static ArrayList<int[]> exploreWaypoints;
    private static int exploreWaypointIndex;

    // Serializar um chunk inteiro (até 24 seções × 4096 blocos) + comprimir
    // dá trabalho pra caber num tick; o backfill de reconexão pode enfileirar
    // centenas de chunks de uma vez, então a fila drena só alguns por tick em
    // vez de travar o jogo por um instante.
    private static final int CHUNK_PAYLOADS_PER_TICK = 2;
    /** No instante do `ChunkEvent.Load` o motor de luz do client ainda pode
     *  não ter calculado nada — serializar aí grava luz zero (um chunk preto
     *  pra sempre; foi o "chão preto" relatado). A fila segura o chunk até a
     *  luz ficar pronta; passado este teto, manda assim mesmo com o fallback
     *  de dia (céu 15) nas camadas que faltarem. */
    private static final long LIGHT_WAIT_TIMEOUT_MS = 5000;
    private static final Deque<PendingChunk> pendingChunkPayloads = new ArrayDeque<>();

    /** Chunk na fila de envio + controle de quanto já esperou pela luz. */
    private static final class PendingChunk {
        final LevelChunk chunk;
        final long enqueuedMs = System.currentTimeMillis();
        /** O motor de luz já ficou ocioso ao menos uma vez desde que este
         *  chunk entrou na fila — sinal de que a luz dele foi calculada. */
        boolean sawLightIdle;

        PendingChunk(LevelChunk chunk) {
            this.chunk = chunk;
        }
    }

    // Reutilizados entre chunks/seções pra não alocar 4096 shorts por seção.
    private static final short[] sectionIndices = new short[SECTION_VOLUME];
    private static final HashMap<BlockState, Integer> sectionPaletteIndex = new HashMap<>();
    private static final ArrayList<BlockState> sectionPalette = new ArrayList<>();

    @SubscribeEvent
    static void onClientTick(ClientTickEvent.Post event) {
        IBaritone baritone = BaritoneAPI.getProvider().getPrimaryBaritone();
        LocalPlayer player = baritone.getPlayerContext().player();
        if (player == null) {
            return;
        }

        ensureConnected();
        if (out == null) {
            return;
        }

        // Instruções do app (chegadas pela thread leitora) executam aqui, na
        // thread do cliente.
        drainCommands(baritone);

        if (!helloSent) {
            helloSent = send(HELLO_MESSAGE);
            if (helloSent) {
                // ChunkEvent.Load only fires once per chunk, when it's
                // loaded — any chunk already loaded before this connection
                // (e.g. the spawn area, loaded during world join before the
                // socket had a chance to connect) never fires again, so its
                // message would be lost forever without this. Runs on every
                // (re)connect, not just the first one — also re-syncs if the
                // Rust app was restarted while the game kept running.
                syncAlreadyLoadedChunks(baritone.getPlayerContext().playerFeet());
                // Reconexão no meio de uma instrução: reenvia o estado atual
                // pro app não ficar com o card preso em "ativo" sem update.
                tickActiveInstruction(baritone);
            }
        }

        // Skin do próprio jogador pro viewer desenhar o modelo de verdade em
        // vez do marcador genérico — só manda quando a textura muda.
        if (helloSent) {
            sendPlayerSkinIfChanged(player);
        }

        ClientLevel level = Minecraft.getInstance().level;
        boolean lightIdle = level == null || !level.getLightEngine().hasLightWork();
        for (int i = 0; i < CHUNK_PAYLOADS_PER_TICK && !pendingChunkPayloads.isEmpty(); i++) {
            PendingChunk pending = pendingChunkPayloads.peek();
            if (lightIdle) {
                pending.sawLightIdle = true;
            }
            boolean forced = System.currentTimeMillis() - pending.enqueuedMs >= LIGHT_WAIT_TIMEOUT_MS;
            if (!pending.sawLightIdle && !forced) {
                break; // luz em processamento: mantém a ordem da fila e tenta depois
            }
            if (!sendChunkVoxels(pending.chunk, forced) && !forced) {
                break; // camada de luz ainda não existe — tenta no próximo tick
            }
            pendingChunkPayloads.poll();
        }

        ticksSinceLastPosition++;
        if (ticksSinceLastPosition >= POSITION_INTERVAL_TICKS) {
            ticksSinceLastPosition = 0;
            BetterBlockPos pos = baritone.getPlayerContext().playerFeet();
            send(String.format(
                    Locale.ROOT,
                    "{\"type\":\"position\",\"x\":%d,\"y\":%d,\"z\":%d,\"yaw\":%.1f,\"pitch\":%.1f}",
                    pos.x, pos.y, pos.z, player.getYRot(), player.getXRot()
            ));
        }

        ticksSinceLastVitals++;
        if (ticksSinceLastVitals >= VITALS_INTERVAL_TICKS) {
            ticksSinceLastVitals = 0;
            FoodData food = player.getFoodData();
            send(String.format(
                    Locale.ROOT,
                    "{\"type\":\"vitals\",\"health\":%.1f,\"max_health\":%.1f,\"hunger\":%d,\"saturation\":%.1f,\"armor_points\":%d}",
                    player.getHealth(),
                    player.getMaxHealth(),
                    food.getFoodLevel(),
                    food.getSaturationLevel(),
                    player.getArmorValue()
            ));
            sendWorldTime();
        }

        // Mobs ao redor do jogador (nome/categoria/posição) pro viewer
        // identificar o que está perto — ver `sendNearbyMobs`.
        ticksSinceLastMobScan++;
        if (ticksSinceLastMobScan >= MOB_SCAN_INTERVAL_TICKS) {
            ticksSinceLastMobScan = 0;
            sendNearbyMobs(player);
        }

        // Progresso da instrução ativa na mesma cadência da posição (4x/s) —
        // suficiente pro card da fila andar, sem linha por tick.
        ticksSinceLastInstructionStatus++;
        if (ticksSinceLastInstructionStatus >= POSITION_INTERVAL_TICKS) {
            ticksSinceLastInstructionStatus = 0;
            tickActiveInstruction(baritone);
        }
    }

    /**
     * Hora real do mundo (0..23999 ticks; 0 = nascer do sol, 6000 = meio-dia,
     * 12000 = pôr do sol, 18000 = meia-noite) — o viewer usa pro ciclo de
     * dia/noite. Usa o clock do overworld (`getOverworldClockTime`, o antigo
     * "day time"): é o relógio que cicla de verdade, mesmo se o bot estiver
     * numa dimensão de céu fixo. Mesma cadência dos vitais (1x/s): o app
     * interpola entre as mensagens, então não precisa de uma linha por tick.
     */
    private static void sendWorldTime() {
        ClientLevel level = Minecraft.getInstance().level;
        if (level == null) {
            return;
        }
        long dayTime = Math.floorMod(level.getOverworldClockTime(), 24000L);
        send(String.format(Locale.ROOT, "{\"type\":\"world_time\",\"day_time\":%d}", dayTime));
    }

    /**
     * Manda a skin do próprio jogador (PNG em base64) pro app desenhar o
     * modelo de verdade no viewer. Os bytes saem do que o jogo já tem: o
     * cache de texturas do client pra skin baixada/customizada, ou o
     * resource pack/jar instalado pra skin padrão — nada é baixado da Mojang
     * aqui (mesma regra de {@code texture_atlas.rs}: ler o que já está
     * instalado, nunca baixar/empacotar asset).
     *
     * <p>Roda a cada tick, mas só envia quando a textura muda: a skin do
     * perfil pode chegar um instante depois do join (até lá o client desenha
     * a skin padrão, que é a resposta honesta — é o que o jogo mostra), então
     * mandar uma vez só no hello perderia a skin real.
     */
    // Diagnóstico temporário: a skin ficava sempre no placeholder cinza e não
    // dava pra saber, sem log, se o problema era `getSkin()`/`skinPngBytes()`
    // nunca resolvendo, o PNG sendo rejeitado do lado Rust, ou outra coisa.
    // Loga só a primeira falha de cada tipo (não every tick) — remover depois
    // de confirmado o que estava acontecendo.
    private static boolean loggedSkinGetFailure;
    private static boolean loggedSkinPngFailure;
    private static boolean loggedSkinSent;
    /** Falha ao resolver os tints de bioma (uma vez por sessão; ver
     *  {@code resolveColumnTints}). */
    private static boolean loggedTintFailure;

    private static void sendPlayerSkinIfChanged(LocalPlayer player) {
        PlayerSkin skin;
        try {
            skin = player.getSkin();
        } catch (RuntimeException e) {
            if (!loggedSkinGetFailure) {
                loggedSkinGetFailure = true;
                BaritoneOrchestratorAddon.LOGGER.warn("[skin] player.getSkin() falhou: {}", e.toString());
            }
            return; // player info/skin ainda não disponível — tenta no próximo tick
        }

        String signature = skin.body().texturePath() + "|" + skin.model().getSerializedName();
        if (signature.equals(lastSkinSignature)) {
            return;
        }

        byte[] png = skinPngBytes(skin);
        if (png == null) {
            if (!loggedSkinPngFailure) {
                loggedSkinPngFailure = true;
                BaritoneOrchestratorAddon.LOGGER.warn(
                        "[skin] skinPngBytes() não achou a textura ainda (texturePath={})",
                        skin.body().texturePath()
                );
            }
            return; // textura ainda não registrada/legível — tenta no próximo tick
        }

        lastSkinSignature = signature;
        if (!loggedSkinSent) {
            loggedSkinSent = true;
            BaritoneOrchestratorAddon.LOGGER.info(
                    "[skin] enviando player_skin: {} bytes de PNG, model={}, texturePath={}",
                    png.length,
                    skin.model().getSerializedName(),
                    skin.body().texturePath()
            );
        }
        send(String.format(
                Locale.ROOT,
                "{\"type\":\"player_skin\",\"name\":\"%s\",\"model\":\"%s\",\"png_base64\":\"%s\"}",
                player.getGameProfile().name(),
                skin.model().getSerializedName(),
                Base64.getEncoder().encodeToString(png)
        ));
    }

    /**
     * PNG da skin: textura em cache do client (skin baixada/customizada) ou
     * direto do resource pack/jar (skin padrão). {@code null} = ainda não dá
     * (tenta de novo no próximo tick).
     */
    private static byte[] skinPngBytes(PlayerSkin skin) {
        Identifier texturePath = skin.body().texturePath();
        try {
            AbstractTexture texture = Minecraft.getInstance().getTextureManager().getTexture(texturePath);
            if (texture instanceof DynamicTexture dynamic && !dynamic.getPixels().isClosed()) {
                return toPngBytes(dynamic.getPixels());
            }
            return Minecraft.getInstance()
                    .getResourceManager()
                    .getResource(texturePath)
                    .map(resource -> {
                        try (InputStream in = resource.open()) {
                            return in.readAllBytes();
                        } catch (IOException e) {
                            return null;
                        }
                    })
                    .orElse(null);
        } catch (RuntimeException | IOException e) {
            return null;
        }
    }

    /**
     * {@code NativeImage} não expõe um encoder PNG público em bytes; passar
     * por um arquivo temporário usa o encoder do próprio jogo (STB) e o
     * arquivo é apagado na sequência. Só roda quando a skin muda.
     */
    private static byte[] toPngBytes(NativeImage image) throws IOException {
        Path tmp = Files.createTempFile("baritone-orchestrator-skin", ".png");
        try {
            image.writeToFile(tmp);
            return Files.readAllBytes(tmp);
        } finally {
            Files.deleteIfExists(tmp);
        }
    }

    /**
     * Snapshot das criaturas vivas num raio ao redor do jogador. É o insumo do
     * viewer pra identificar mobs (nome/categoria/distância/vida) e a detecção
     * que o `SurvivalProcess` do spec vai usar — hoje ninguém reage a isso
     * ainda. Jogadores ficam de fora (não são mobs) e a lista é o estado
     * atual, não um delta: quem saiu do raio desaparece do app sozinho.
     *
     * <p>A categoria é classificada aqui pelo tipo real do jogo. `NeutralMob`
     * vem antes de `Enemy` porque lobo, abelha, enderman e piglin zumbificado
     * são de categoria `monster` no registro mas não atacam sem provocação.
     */
    private static void sendNearbyMobs(LocalPlayer player) {
        List<LivingEntity> found = player.level().getEntitiesOfClass(
                LivingEntity.class,
                player.getBoundingBox().inflate(MOB_SCAN_RADIUS),
                entity -> entity != player && entity.isAlive() && !(entity instanceof Player));
        found.sort(Comparator.comparingDouble(entity -> entity.distanceToSqr(player)));

        JsonArray entities = new JsonArray();
        for (LivingEntity entity : found) {
            if (entities.size() >= MAX_MOBS) {
                break;
            }
            entities.add(mobJson(entity, player));
        }

        JsonObject message = new JsonObject();
        message.addProperty("type", "entities");
        message.addProperty("radius", MOB_SCAN_RADIUS);
        message.add("entities", entities);
        send(message.toString());
    }

    /** Uma entidade viva no formato de `mobs.rs` (lado Rust). */
    private static JsonObject mobJson(LivingEntity entity, LocalPlayer player) {
        JsonObject mob = new JsonObject();
        mob.addProperty("id", entity.getId());
        mob.addProperty("kind", BuiltInRegistries.ENTITY_TYPE.getKey(entity.getType()).getPath());
        mob.addProperty("name", entity.getDisplayName().getString());
        mob.addProperty("category", mobCategory(entity));
        mob.addProperty("x", round2(entity.getX()));
        mob.addProperty("y", round2(entity.getY()));
        mob.addProperty("z", round2(entity.getZ()));
        mob.addProperty("health", round2(entity.getHealth()));
        mob.addProperty("max_health", round2(entity.getMaxHealth()));
        mob.addProperty("distance", round2(Math.sqrt(entity.distanceToSqr(player))));
        mob.addProperty("height", round2(entity.getBbHeight()));
        // Pose real pro viewer orientar o modelo: yaw do corpo (o mesmo que o
        // renderer do jogo usa), pitch da cabeça e o yaw da cabeça *relativo*
        // ao corpo — exatamente o que vira `head.yRot` no modelo vanilla.
        mob.addProperty("yaw", round2(entity.yBodyRot));
        mob.addProperty("pitch", round2(entity.getXRot()));
        mob.addProperty("head_yaw", round2(Mth.wrapDegrees(entity.getYRot() - entity.yBodyRot)));
        mob.addProperty("is_baby", entity.isBaby());
        // Só a ovelha tem camada tingível hoje: a cor da lã resolvida pelo
        // próprio jogo. Tosquiada não manda `tint` — sem lã, sem sobreposição.
        if (entity instanceof Sheep sheep && !sheep.isSheared()) {
            mob.addProperty("tint", sheep.getColor().getTextureDiffuseColor() & 0xFFFFFF);
        }
        return mob;
    }

    /** hostil = ataca; neutro = só reage se provocado; passivo = bicho de
     *  fazenda/ambiente; outro = o que sobra (villager, golem de neve...). */
    private static String mobCategory(LivingEntity entity) {
        if (entity instanceof NeutralMob) {
            return "neutral";
        }
        if (entity instanceof Enemy) {
            return "hostile";
        }
        MobCategory category = entity.getType().getCategory();
        if (entity instanceof Animal
                || entity instanceof AbstractVillager
                || entity instanceof AbstractGolem
                || category == MobCategory.CREATURE
                || category == MobCategory.AMBIENT
                || category == MobCategory.AXOLOTLS
                || category == MobCategory.UNDERGROUND_WATER_CREATURE
                || category == MobCategory.WATER_CREATURE
                || category == MobCategory.WATER_AMBIENT) {
            return "passive";
        }
        return "other";
    }

    /** Duas casas bastam pro viewer (ele interpola a posição) e mantêm o
     *  payload pequeno com dezenas de mobs. */
    private static double round2(double value) {
        return Math.round(value * 100.0) / 100.0;
    }

    /** Drena a fila do canal reverso e executa na thread do cliente. */
    private static void drainCommands(IBaritone baritone) {
        String line;
        while ((line = pendingCommands.poll()) != null) {
            try {
                JsonObject message = JsonParser.parseString(line).getAsJsonObject();
                switch (message.get("type").getAsString()) {
                    case "instruction" -> handleInstruction(baritone, message);
                    case "cancel" -> cancelActiveInstruction(baritone);
                    default -> { }
                }
            } catch (RuntimeException e) {
                // Linha malformada (JSON quebrado, campo faltando) não pode
                // derrubar o jogo — ignora e segue.
            }
        }
    }

    /**
     * Executa uma instrução do app chamando o processo nativo do Baritone:
     * {@code travel_to} → {@link GoalXZ} + {@code ICustomGoalProcess};
     * {@code explore} → com `radius`+`style`, percorre waypoints próprios
     * ({@link #buildExploreWaypoints}); sem eles, {@code IExploreProcess}
     * nativo ({@code explore(origemX, origemZ)}), que não tem forma definida;
     * {@code mine}/{@code build} → {@code IBuilderProcess} com um schematic
     * esparso da lista de blocos (ar = quebrar, ver
     * {@link OrchestratorSchematic}).
     */
    private static void handleInstruction(IBaritone baritone, JsonObject message) {
        String id = message.get("id").getAsString();
        String kind = message.get("kind").getAsString();
        BetterBlockPos feet = baritone.getPlayerContext().playerFeet();

        switch (kind) {
            case "travel_to" -> {
                int x = message.get("x").getAsInt();
                int z = message.get("z").getAsInt();
                baritone.getCustomGoalProcess().setGoalAndPath(new GoalXZ(x, z));
                activeInstructionId = id;
                activeInstructionKind = kind;
                activeTargetX = x;
                activeTargetZ = z;
                // Progresso = fração da distância em linha reta já vencida;
                // é aproximado (o caminho real do Baritone desvia de
                // obstáculos), mas é medido do mundo real, não chutado.
                activeInitialDistance = Math.max(1.0, Math.hypot(x - feet.x, z - feet.z));
                sendInstructionStatus("active", 0.0f);
            }
            case "explore" -> {
                int originX = message.has("x") ? message.get("x").getAsInt() : feet.x;
                int originZ = message.has("z") ? message.get("z").getAsInt() : feet.z;
                if (message.has("radius") && message.has("style")) {
                    ArrayList<int[]> waypoints = buildExploreWaypoints(
                            originX, originZ, message.get("radius").getAsInt(), message.get("style").getAsString());
                    if (!waypoints.isEmpty()) {
                        exploreWaypoints = waypoints;
                        exploreWaypointIndex = 0;
                        activeInstructionId = id;
                        activeInstructionKind = "explore_waypoints";
                        int[] first = waypoints.get(0);
                        baritone.getCustomGoalProcess().setGoalAndPath(new GoalXZ(first[0], first[1]));
                        sendInstructionStatus("active", 0.0f);
                        return;
                    }
                }
                baritone.getExploreProcess().explore(originX, originZ);
                activeInstructionId = id;
                activeInstructionKind = kind;
                // Explore nativo é contínuo (não tem "chegou"): fica ativo,
                // sem progresso, até o app cancelar.
                sendInstructionStatus("active", 0.0f);
            }
            case "mine", "build" -> startSchematicInstruction(baritone, id, kind, message);
            default -> { }
        }
    }

    /**
     * Executa {@code mine}/{@code build} do editor de schematic: a lista
     * esparsa de blocos (posição absoluta + nome) vira um
     * {@link OrchestratorSchematic} e o {@code BuilderProcess} do Baritone
     * navega, quebra e coloca sozinho. `air` como alvo = quebrar, qualquer
     * outro estado = colocar — o mesmo caminho que o `clearArea` usa.
     */
    private static void startSchematicInstruction(IBaritone baritone, String id, String kind, JsonObject message) {
        activeInstructionId = id;
        activeInstructionKind = kind;
        schematicStarted = false;
        schematicWaitTicks = 0;

        JsonArray blocks = message.has("blocks") ? message.getAsJsonArray("blocks") : null;
        if (blocks == null || blocks.isEmpty() || blocks.size() > MAX_SCHEMATIC_BLOCKS) {
            System.out.println("[orchestrator] " + kind + " recusado: lista de blocos ausente/vazia/grande demais");
            finishActiveInstruction("failed");
            return;
        }

        // Primeira passada: caixa envolvente (o schematic é local ao canto) e
        // quantos nomes de bloco o registry do jogo não conhece.
        int minX = Integer.MAX_VALUE, minY = Integer.MAX_VALUE, minZ = Integer.MAX_VALUE;
        int maxX = Integer.MIN_VALUE, maxY = Integer.MIN_VALUE, maxZ = Integer.MIN_VALUE;
        int unknown = 0;
        for (JsonElement element : blocks) {
            JsonObject block = element.getAsJsonObject();
            if (resolveBlockState(block.get("block").getAsString()) == null) {
                unknown++;
                continue;
            }
            int x = block.get("x").getAsInt();
            int y = block.get("y").getAsInt();
            int z = block.get("z").getAsInt();
            minX = Math.min(minX, x);
            maxX = Math.max(maxX, x);
            minY = Math.min(minY, y);
            maxY = Math.max(maxY, y);
            minZ = Math.min(minZ, z);
            maxZ = Math.max(maxZ, z);
        }
        if (maxX < minX) {
            System.out.println("[orchestrator] " + kind + " recusado: nenhum bloco conhecido (" + unknown + " ignorados)");
            finishActiveInstruction("failed");
            return;
        }

        // Segunda passada: posições locais ao canto mínimo (0..size-1), que é
        // o que o `BuilderProcess` espera do schematic.
        Map<Long, BlockState> targets = new HashMap<>();
        for (JsonElement element : blocks) {
            JsonObject block = element.getAsJsonObject();
            BlockState state = resolveBlockState(block.get("block").getAsString());
            if (state == null) {
                continue;
            }
            targets.put(
                    BlockPos.asLong(
                            block.get("x").getAsInt() - minX,
                            block.get("y").getAsInt() - minY,
                            block.get("z").getAsInt() - minZ),
                    state);
        }

        OrchestratorSchematic schematic = new OrchestratorSchematic(
                maxX - minX + 1, maxY - minY + 1, maxZ - minZ + 1, targets);
        BlockPos origin = new BlockPos(minX, minY, minZ);

        // Criativo: o builder do Baritone não busca materiais (`Missing
        // materials for at least:`) e o inventário criativo normalmente não tem
        // o bloco escolhido na hotbar. Dá os blocos por pacote criativo e adia
        // o `build` até o servidor confirmar (1-2 ticks) — senão o builder
        // pausa por "falta de material" mesmo podendo pegar qualquer item.
        if ("build".equals(kind)) {
            LocalPlayer player = baritone.getPlayerContext().player();
            List<Item> needed = neededItems(targets);
            if (player != null && !needed.isEmpty()) {
                giveMissingCreativeItems(player, needed);
                if (!inventoryHasAll(player, needed)) {
                    pendingSchematic = schematic;
                    pendingSchematicOrigin = origin;
                    pendingSchematicItems = needed;
                    pendingSchematicTicks = 0;
                    System.out.println("[orchestrator] build aguardando " + needed.size()
                            + " bloco(s) entrarem no inventário (criativo)");
                    sendInstructionStatus("active", null);
                    return;
                }
            }
        }

        baritone.getBuilderProcess().build("orchestrator", schematic, origin);
        System.out.println("[orchestrator] " + kind + " com " + targets.size() + " blocos ("
                + unknown + " nomes desconhecidos ignorados) em "
                + (maxX - minX + 1) + "x" + (maxY - minY + 1) + "x" + (maxZ - minZ + 1));
        sendInstructionStatus("active", 0.0f);
    }

    /** Nome sem namespace (é o que trafega no protocolo) → estado padrão do
     *  bloco. `null` = o registry do jogo não conhece esse nome (bloco de mod
     *  que não está instalado, nome de textura que não é bloco...). */
    private static BlockState resolveBlockState(String name) {
        if ("air".equals(name) || "cave_air".equals(name) || "void_air".equals(name)) {
            return Blocks.AIR.defaultBlockState();
        }
        return BuiltInRegistries.BLOCK
                .getOptional(Identifier.withDefaultNamespace(name))
                .map(block -> block.defaultBlockState())
                .orElse(null);
    }

    /** Itens necessários pra colocar os blocos pedidos (bloco → item; bloco
     *  sem forma de item, ex: água, não entra). */
    private static List<Item> neededItems(Map<Long, BlockState> targets) {
        Set<Item> items = new LinkedHashSet<>();
        for (BlockState state : targets.values()) {
            if (state.isAir()) continue;
            Item item = state.getBlock().asItem();
            if (item != Items.AIR) items.add(item);
        }
        return new ArrayList<>(items);
    }

    private static boolean inventoryHasAll(LocalPlayer player, List<Item> items) {
        for (Item item : items) {
            if (!player.getInventory().contains(new ItemStack(item))) return false;
        }
        return true;
    }

    /**
     * Criativo: entrega no inventário os blocos que faltam, via
     * {@code handleCreativeModeItemAdd} — o mesmo pacote que arrastar um item
     * da tela criativa manda, e o servidor só aceita pra quem tem materiais
     * infinitos (`hasInfiniteMaterials`). Preenche primeiro a hotbar (slots
     * 36..44 do menu do inventário), depois o inventário principal (9..35);
     * nunca sobrescreve item existente. Em survival não faz nada — lá os
     * materiais têm que vir do mundo (a árvore de baú/craft/mina do spec).
     */
    private static void giveMissingCreativeItems(LocalPlayer player, List<Item> items) {
        MultiPlayerGameMode gameMode = Minecraft.getInstance().gameMode;
        if (gameMode == null || !player.hasInfiniteMaterials()) {
            return;
        }
        Inventory inventory = player.getInventory();
        List<Integer> freeSlots = new ArrayList<>();
        for (int slot = 0; slot < 9; slot++) {
            if (inventory.getItem(slot).isEmpty()) freeSlots.add(slot);
        }
        for (int slot = 9; slot < 36; slot++) {
            if (inventory.getItem(slot).isEmpty()) freeSlots.add(slot);
        }
        int next = 0;
        for (Item item : items) {
            if (inventory.contains(new ItemStack(item))) continue;
            if (next >= freeSlots.size()) {
                System.out.println("[orchestrator] inventário sem espaço no criativo pra: " + item);
                break;
            }
            int inventorySlot = freeSlots.get(next++);
            // Índice do `Inventory` -> slot do menu do jogador (hotbar 0..8 =
            // 36..44; inventário principal 9..35 = 9..35). O servidor valida
            // 1..45 em `inventoryMenu.getSlot(...)`.
            int menuSlot = inventorySlot < 9 ? 36 + inventorySlot : inventorySlot;
            gameMode.handleCreativeModeItemAdd(new ItemStack(item, 64), menuSlot);
        }
    }

    /**
     * Gera os waypoints do raio pedido nos dois padrões. O passo entre faixas
     * (zigue-zague) e anéis (círculos) vem da render distance efetiva do
     * cliente: passar por dentro dela já carrega os chunks, então repetir de 16
     * em 16 blocos só faria o bot andar mais devagar sem revelar nada novo.
     */
    private static ArrayList<int[]> buildExploreWaypoints(int originX, int originZ, int radius, String style) {
        int step = Math.max(16, Minecraft.getInstance().options.getEffectiveRenderDistance() * 16);
        ArrayList<int[]> points = new ArrayList<>();
        if ("zigzag".equals(style)) {
            boolean leftToRight = true;
            for (int dz = 0; dz <= radius && points.size() < MAX_EXPLORE_WAYPOINTS; dz += step) {
                // Faixa central uma vez; acima e abaixo dela, uma de cada lado.
                for (int sign = dz == 0 ? 1 : -1; sign <= 1 && points.size() < MAX_EXPLORE_WAYPOINTS; sign += 2) {
                    int z = originZ + dz * sign;
                    points.add(new int[]{leftToRight ? originX - radius : originX + radius, z});
                    points.add(new int[]{leftToRight ? originX + radius : originX - radius, z});
                    leftToRight = !leftToRight;
                }
            }
        } else {
            boolean clockwise = true;
            for (int ring = step; ring <= radius && points.size() < MAX_EXPLORE_WAYPOINTS; ring += step) {
                // Pontos a cada ~meio passo de arco: caminhar entre dois pontos
                // consecutivos é uma corda curta, então o anel sai suave.
                int samples = Math.max(8, (int) Math.round(2 * Math.PI * ring / (step / 2.0)));
                for (int i = 0; i < samples && points.size() < MAX_EXPLORE_WAYPOINTS; i++) {
                    double angle = 2 * Math.PI * i / samples * (clockwise ? 1 : -1);
                    points.add(new int[]{
                        originX + (int) Math.round(ring * Math.cos(angle)),
                        originZ + (int) Math.round(ring * Math.sin(angle)),
                    });
                }
                clockwise = !clockwise; // anéis em sentidos alternados: menos deslocamento entre eles
            }
        }
        return points;
    }

    private static void cancelActiveInstruction(IBaritone baritone) {
        if (activeInstructionId == null) {
            return;
        }
        baritone.getPathingBehavior().cancelEverything();
        // `Mine`/`Build` rodam no `BuilderProcess`, que não para só com o
        // cancelamento do pathing — soltar o controle dele mata a tarefa.
        baritone.getBuilderProcess().onLostControl();
        clearActiveInstruction();
    }

    /**
     * Confere se a instrução ativa terminou e reporta progresso. `travel_to`:
     * o Baritone larga o goal ao chegar (`getGoal() == null`) — se estava
     * perto do alvo é `done`, senão foi interrompido (`failed`, ex: `#stop`
     * digitado no jogo). `explore_waypoints`: cada waypoint alcançado (ou
     * abandonado, se o pathing desistiu — um ponto sobre lava não pode travar
     * a exploração inteira) avança o índice; o último fecha a instrução.
     * `explore` nativo: se o processo parou sozinho, `failed`.
     */
    private static void tickActiveInstruction(IBaritone baritone) {
        if (activeInstructionId == null) {
            return;
        }
        if ("travel_to".equals(activeInstructionKind)) {
            BetterBlockPos feet = baritone.getPlayerContext().playerFeet();
            double distance = Math.hypot(activeTargetX - feet.x, activeTargetZ - feet.z);
            Goal goal = baritone.getCustomGoalProcess().getGoal();
            if (goal == null) {
                finishActiveInstruction(distance <= ARRIVAL_RADIUS_BLOCKS ? "done" : "failed");
                return;
            }
            if (distance <= ARRIVAL_RADIUS_BLOCKS) {
                finishActiveInstruction("done");
                return;
            }
            float progress = (float) Math.min(1.0, Math.max(0.0, 1.0 - distance / activeInitialDistance));
            sendInstructionStatus("active", progress);
        } else if ("explore_waypoints".equals(activeInstructionKind)) {
            BetterBlockPos feet = baritone.getPlayerContext().playerFeet();
            int[] waypoint = exploreWaypoints.get(exploreWaypointIndex);
            double distance = Math.hypot(waypoint[0] - feet.x, waypoint[1] - feet.z);
            boolean arrived = distance <= ARRIVAL_RADIUS_BLOCKS;
            if (arrived || baritone.getCustomGoalProcess().getGoal() == null) {
                exploreWaypointIndex++;
                if (exploreWaypointIndex >= exploreWaypoints.size()) {
                    finishActiveInstruction("done");
                    return;
                }
                int[] next = exploreWaypoints.get(exploreWaypointIndex);
                baritone.getCustomGoalProcess().setGoalAndPath(new GoalXZ(next[0], next[1]));
            }
            sendInstructionStatus("active", (float) exploreWaypointIndex / exploreWaypoints.size());
        } else if ("explore".equals(activeInstructionKind) && !baritone.getExploreProcess().isActive()) {
            finishActiveInstruction("failed");
        } else if ("mine".equals(activeInstructionKind) || "build".equals(activeInstructionKind)) {
            if (pendingSchematic != null) {
                // Build no criativo esperando os itens entrarem no inventário
                // (ver `giveMissingCreativeItems`) — solta o builder quando
                // estiverem lá, ou depois da carência.
                pendingSchematicTicks++;
                LocalPlayer player = baritone.getPlayerContext().player();
                if ((player != null && inventoryHasAll(player, pendingSchematicItems))
                        || pendingSchematicTicks > CREATIVE_WAIT_TICKS) {
                    baritone.getBuilderProcess().build("orchestrator", pendingSchematic, pendingSchematicOrigin);
                    pendingSchematic = null;
                    pendingSchematicItems = null;
                }
                sendInstructionStatus("active", null);
                return;
            }
            if (baritone.getBuilderProcess().isActive()) {
                schematicStarted = true;
                // O BuilderProcess não expõe contagem de blocos/andamento, então
                // reporta sem fração em vez de inventar um número. Pausado =
                // faltou material (`Missing materials` no chat do jogo) — melhor
                // um "pausado" honesto do que um "ativo" que nunca anda.
                sendInstructionStatus(baritone.getBuilderProcess().isPaused() ? "paused" : "active", null);
            } else if (schematicStarted) {
                finishActiveInstruction("done");
            } else if (++schematicWaitTicks > SCHEMATIC_START_GRACE_TICKS) {
                // Nunca ficou ativo (sem caminho, blocos inalcançáveis...):
                // falha honesta em vez de mentir "concluído".
                finishActiveInstruction("failed");
            }
        }
    }

    private static void finishActiveInstruction(String status) {
        sendInstructionStatus(status, "done".equals(status) ? 1.0f : null);
        clearActiveInstruction();
    }

    private static void clearActiveInstruction() {
        activeInstructionId = null;
        activeInstructionKind = null;
        exploreWaypoints = null;
        exploreWaypointIndex = 0;
        schematicStarted = false;
        schematicWaitTicks = 0;
        pendingSchematic = null;
        pendingSchematicItems = null;
        pendingSchematicTicks = 0;
    }

    /** `progress` só vai no JSON quando existe — ver `addon_socket.rs`. */
    private static void sendInstructionStatus(String status, Float progress) {
        if (activeInstructionId == null) {
            return;
        }
        if (progress == null) {
            send(String.format(
                    Locale.ROOT,
                    "{\"type\":\"instruction_status\",\"id\":\"%s\",\"status\":\"%s\"}",
                    activeInstructionId, status
            ));
        } else {
            send(String.format(
                    Locale.ROOT,
                    "{\"type\":\"instruction_status\",\"id\":\"%s\",\"status\":\"%s\",\"progress\":%.3f}",
                    activeInstructionId, status, progress
            ));
        }
    }

    /**
     * Enfileira o chunk recém-carregado pro envio de {@code chunk_voxels}.
     * Só enfileira: a serialização roda na fila drenada por
     * {@code onClientTick}, pra um teleport/join que carrega centenas de
     * chunks de uma vez não travar o jogo.
     *
     * <p>Deliberately does NOT send on {@link ChunkEvent.Unload} — see
     * {@code addon_socket.rs} for why this is a cumulative "seen" footprint,
     * not a live render-distance window.
     */
    @SubscribeEvent
    static void onChunkLoad(ChunkEvent.Load event) {
        if (!(event.getLevel() instanceof ClientLevel) || out == null) {
            return;
        }
        pendingChunkPayloads.add(new PendingChunk((LevelChunk) event.getChunk()));
    }

    /**
     * Manda o chunk inteiro: cada seção 16×16×16 não-vazia vira paleta +
     * 4096 índices, tudo comprimido com zlib e base64 no JSON. É o mundo real
     * (relevo, cavernas, minérios), não só a superfície que dá pra ver de
     * cima — ver {@code docs/SPEC.md}, "Blocos 3D", e {@code world_cache.rs}.
     */
    private static boolean sendChunkVoxels(LevelChunk chunk, boolean force) {
        ChunkPos pos = chunk.getPos();
        byte[] payload = serializeChunk(chunk, force);
        if (payload == null) {
            return false; // luz ainda não pronta — ver `onClientTick`
        }
        String encoded = Base64.getEncoder().encodeToString(payload);
        send(String.format(
                Locale.ROOT,
                "{\"type\":\"chunk_voxels\",\"x\":%d,\"z\":%d,\"data\":\"%s\"}",
                pos.x(), pos.z(), encoded
        ));
        return true;
    }

    private static byte[] serializeChunk(LevelChunk chunk, boolean force) {
        LevelChunkSection[] sections = chunk.getSections();

        int nonEmptySections = 0;
        for (LevelChunkSection section : sections) {
            if (!section.hasOnlyAir()) {
                nonEmptySections++;
            }
        }

        // Y do bloco mais alto de cada coluna (x + z*16) — é o Y em que os
        // tints de bioma são amostrados: o jogo resolve a cor na posição do
        // bloco desenhado, e o que aparece é o bioma da superfície.
        int[] topY = new int[TINT_COLUMNS];
        for (int i = 0; i < TINT_COLUMNS; i++) {
            topY[i] = Integer.MIN_VALUE;
        }

        ByteArrayOutputStream raw = new ByteArrayOutputStream(64 * 1024);
        raw.write(VOXEL_FORMAT_VERSION);
        raw.write(nonEmptySections);
        ClientLevel level = Minecraft.getInstance().level;
        if (!force && level != null && level.getLightEngine().hasLightWork()) {
            return null; // motor de luz ainda processando — tenta no próximo tick
        }

        for (int i = 0; i < sections.length; i++) {
            LevelChunkSection section = sections[i];
            if (section.hasOnlyAir()) {
                continue; // seção ausente = ar (ver decode_voxels no Rust)
            }

            int sectionY = chunk.getSectionYFromSectionIndex(i);
            sectionPalette.clear();
            sectionPaletteIndex.clear();

            // Ordem dos índices igual à do PalettedContainer vanilla:
            // x + z*16 + y*256.
            for (int y = 0; y < 16; y++) {
                for (int z = 0; z < 16; z++) {
                    for (int x = 0; x < 16; x++) {
                        BlockState state = section.getBlockState(x, y, z);
                        Integer index = sectionPaletteIndex.get(state);
                        if (index == null) {
                            index = sectionPalette.size();
                            sectionPalette.add(state);
                            sectionPaletteIndex.put(state, index);
                        }
                        sectionIndices[(y << 8) | (z << 4) | x] = (short) (int) index;
                        if (!state.isAir()) {
                            int column = (z << 4) | x;
                            int worldY = sectionY * 16 + y;
                            if (worldY > topY[column]) {
                                topY[column] = worldY;
                            }
                        }
                    }
                }
            }

            writeI8(raw, sectionY);
            writeU16(raw, sectionPalette.size());
            for (BlockState state : sectionPalette) {
                byte[] name = BuiltInRegistries.BLOCK
                        .getKey(state.getBlock())
                        .getPath()
                        .getBytes(StandardCharsets.UTF_8);
                writeU16(raw, name.length);
                raw.write(name, 0, name.length);
                raw.write(voxelFlags(state));
                raw.write(voxelLevel(state));
                // Props do blockstate (v3): o viewer escolhe a variante do
                // modelo com isso (tocha de parede, escada, cerca...).
                byte[] props = blockStateProps(state).getBytes(StandardCharsets.UTF_8);
                writeU16(raw, props.length);
                raw.write(props, 0, props.length);
            }
            for (short index : sectionIndices) {
                writeU16(raw, index & 0xFFFF);
            }

            // Luz real do jogo (tocha, lava, céu — já propagadas pelo motor de
            // luz do cliente) por posição: dois nibbles por byte, mesmo índice
            // dos blocos. `getDataLayerData` entrega a seção inteira já em
            // nibbles; 4096 consultas ao motor por camada custariam caro
            // demais na serialização de um chunk.
            SectionPos sectionPos = SectionPos.of(chunk.getPos(), chunk.getSectionYFromSectionIndex(i));
            DataLayer blockLight = level == null
                    ? null
                    : level.getLightEngine().getLayerListener(LightLayer.BLOCK).getDataLayerData(sectionPos);
            DataLayer skyLight = level == null
                    ? null
                    : level.getLightEngine().getLayerListener(LightLayer.SKY).getDataLayerData(sectionPos);
            if (!force && (blockLight == null || skyLight == null)) {
                return null; // camada ainda não carregada — tenta no próximo tick
            }
            for (int y = 0; y < 16; y++) {
                for (int z = 0; z < 16; z++) {
                    for (int x = 0; x < 16; x++) {
                        // Camada ausente no envio forçado: fallback de dia (céu
                        // 15, bloco 0) — melhor que um chunk preto.
                        int block = blockLight == null ? 0 : blockLight.get(x, y, z);
                        int sky = skyLight == null ? 15 : skyLight.get(x, y, z);
                        raw.write((block & 0xF) | (sky << 4));
                    }
                }
            }
        }

        byte[] tints = resolveColumnTints(chunk, topY);
        raw.write(tints != null ? 1 : 0);
        if (tints != null) {
            raw.write(tints, 0, tints.length);
        }

        return deflate(raw.toByteArray());
    }

    /**
     * Cores de bioma por coluna (grama, folhagem e água; 256 colunas cada, no
     * formato {@code r, g, b}) — as mesmas que o jogo usa pra tingir o terreno
     * em runtime: {@link BiomeColors} resolve o colormap de
     * temperatura/umidade, o override do bioma e o modificador de
     * pântano/floresta escura exatamente como no render. Sem isso o viewer só
     * consegue um verde fixo, e nenhum bioma "parece" um bioma.
     *
     * <p>O Y amostrado é o do bloco mais alto da coluna ({@code topY}), que é
     * onde o jogador enxerga o bioma. Sem level (ou chunk de outro level) e em
     * qualquer falha, devolve {@code null} — o payload sai com
     * {@code tem_tints = 0} e o viewer cai nas aproximações antigas em vez de
     * receber cor inventada.
     */
    private static byte[] resolveColumnTints(LevelChunk chunk, int[] topY) {
        ClientLevel level = Minecraft.getInstance().level;
        if (level == null || chunk.getLevel() != level) {
            return null;
        }
        try {
            byte[] out = new byte[TINT_COLUMNS * 9]; // 3 mapas × 256 colunas × 3 canais
            BlockPos.MutableBlockPos pos = new BlockPos.MutableBlockPos();
            int minY = level.getMinY();
            int originX = chunk.getPos().getMinBlockX();
            int originZ = chunk.getPos().getMinBlockZ();
            for (int z = 0; z < 16; z++) {
                for (int x = 0; x < 16; x++) {
                    int column = (z << 4) | x;
                    int y = topY[column] == Integer.MIN_VALUE ? minY : topY[column];
                    pos.set(originX + x, y, originZ + z);
                    writeRgb(out, column, BiomeColors.getAverageGrassColor(level, pos));
                    writeRgb(out, TINT_COLUMNS + column, BiomeColors.getAverageFoliageColor(level, pos));
                    writeRgb(out, 2 * TINT_COLUMNS + column, BiomeColors.getAverageWaterColor(level, pos));
                }
            }
            return out;
        } catch (RuntimeException e) {
            if (!loggedTintFailure) {
                loggedTintFailure = true;
                BaritoneOrchestratorAddon.LOGGER.warn("[tint] falha ao resolver cores de bioma: {}", e.toString());
            }
            return null;
        }
    }

    /** Grava `r, g, b` de uma cor ARGB (formato do {@link BiomeColors}) na
     *  posição da coluna do payload de tints. */
    private static void writeRgb(byte[] out, int column, int argb) {
        int base = column * 3;
        out[base] = (byte) ((argb >> 16) & 0xFF);
        out[base + 1] = (byte) ((argb >> 8) & 0xFF);
        out[base + 2] = (byte) (argb & 0xFF);
    }

    /**
     * Flags de renderização por entrada de paleta — o viewer do app usa isso
     * pro face culling sem precisar de uma lista de nomes de bloco:
     * {@code RENDER} = dá pra desenhar como cubo/bloco (ar e decoração
     * substituível, tipo grama alta, ficam de fora); {@code OCCLUDES} = o
     * bloco esconde as faces dos vizinhos; {@code FLUID} = água/lava — o
     * viewer desenha com altura de superfície (nível) e textura animada em
     * vez de cubo opaco.
     *
     * <p>Fluido de propósito NÃO é marcado como oclusor: se marcasse, a face
     * do chão/fundo contra a água sumiria e, como a água é translúcida, daria
     * pra ver o cenário vazio através dela. Mesmo-fluido o viewer culla pelo
     * nome do bloco.
     */
    private static int voxelFlags(BlockState state) {
        boolean liquid = state.getBlock() instanceof LiquidBlock;
        boolean fluid = liquid && !state.getFluidState().isEmpty();
        boolean render = !state.isAir() && (fluid || !isReplaceableDecoration(state));
        if (!render) {
            return 0;
        }
        int flags = VOXEL_FLAG_RENDER;
        if (fluid) {
            flags |= VOXEL_FLAG_FLUID;
        } else if (state.isSolidRender()) {
            flags |= VOXEL_FLAG_OCCLUDES;
        }
        return flags;
    }

    /**
     * Bloco substituível que o viewer escolhe não desenhar como cubo cheio:
     * grama alta, flor, muda (modelos em cruz) ficam fora — viram cubos e
     * poluiriam a cena. <b>Mas nem todo {@code canBeReplaced()} é planta</b>:
     * videira e os blocos de face ({@link MultifaceBlock}: líquen brilhante,
     * veia de sculk) também são {@code .replaceable()} no registro vanilla e
     * são geometria visível colada nas paredes. Sem esta exceção eles saíam do
     * payload com flags zero e um bioma de selva aparecia sem videira nenhuma.
     */
    private static boolean isReplaceableDecoration(BlockState state) {
        if (!state.canBeReplaced()) {
            return false;
        }
        return !(state.getBlock() instanceof VineBlock || state.getBlock() instanceof MultifaceBlock);
    }

    /**
     * Nível do fluido no formato do blockstate vanilla: {@code 0} = fonte,
     * {@code 1..=7} = fluindo (mais alto = mais raso), {@code 8} = caindo.
     * Fora de água/lava é sempre 0 (o viewer só interpreta com a flag FLUID).
     * O viewer converte isso na altura da superfície — ver
     * {@code PaletteEntry::fluid_height} no Rust e {@code fluidHeight} no
     * viewer.
     */
    private static int voxelLevel(BlockState state) {
        if (!(state.getBlock() instanceof LiquidBlock)) {
            return 0;
        }
        FluidState fluid = state.getFluidState();
        if (fluid.isEmpty() || fluid.isSource()) {
            return 0;
        }
        int amount = fluid.getAmount(); // 1..8, maior = mais cheio
        return amount >= 8 ? 8 : 8 - amount;
    }

    /**
     * Propriedades do blockstate no formato `nome=valor,nome=valor` (ordenado
     * por nome, pra ser determinístico) — o app casa isso com as chaves de
     * `variants`/`multipart` do blockstate pra escolher o modelo certo.
     */
    private static String blockStateProps(BlockState state) {
        ArrayList<String> props = new ArrayList<>();
        state.getValues().forEach(value -> props.add(value.toString()));
        props.sort(null);
        return String.join(",", props);
    }

    private static void writeU16(ByteArrayOutputStream out, int value) {
        out.write(value & 0xFF);
        out.write((value >>> 8) & 0xFF);
    }

    private static void writeI8(ByteArrayOutputStream out, int value) {
        out.write(value & 0xFF);
    }

    /** zlib (formato com header, igual ao `flate2::ZlibDecoder` do lado Rust). */
    private static byte[] deflate(byte[] input) {
        Deflater deflater = new Deflater(Deflater.DEFAULT_COMPRESSION);
        try {
            deflater.setInput(input);
            deflater.finish();
            ByteArrayOutputStream out = new ByteArrayOutputStream(Math.max(1024, input.length / 8));
            byte[] buffer = new byte[16 * 1024];
            while (!deflater.finished()) {
                int written = deflater.deflate(buffer);
                if (written > 0) {
                    out.write(buffer, 0, written);
                } else if (deflater.needsInput()) {
                    break; // não deve acontecer depois de finish(), mas evita loop infinito
                }
            }
            return out.toByteArray();
        } finally {
            deflater.end();
        }
    }

    /**
     * Backfills the chunks that were already resident on the client before
     * this connection existed — see the call site. Scans a square of
     * {@code getEffectiveRenderDistance()} chunks around the player and
     * enqueues each with {@code getChunk(x, z, false)} (non-forcing: returns
     * null instead of loading it), so this never pulls in chunks the client
     * doesn't already have.
     */
    private static void syncAlreadyLoadedChunks(BetterBlockPos center) {
        ClientLevel level = Minecraft.getInstance().level;
        if (level == null) {
            return;
        }
        int centerX = center.x >> 4;
        int centerZ = center.z >> 4;
        int radius = Minecraft.getInstance().options.getEffectiveRenderDistance();

        for (int dx = -radius; dx <= radius; dx++) {
            for (int dz = -radius; dz <= radius; dz++) {
                LevelChunk chunk = level.getChunkSource().getChunk(centerX + dx, centerZ + dz, false);
                if (chunk != null) {
                    pendingChunkPayloads.add(new PendingChunk(chunk));
                }
            }
        }
    }

    private static void ensureConnected() {
        if (socket != null && socket.isConnected() && !socket.isClosed()) {
            return;
        }
        long now = System.currentTimeMillis();
        if (now < nextReconnectAttemptMs) {
            return;
        }
        nextReconnectAttemptMs = now + RECONNECT_BACKOFF_MS;
        try {
            Socket newSocket = new Socket();
            newSocket.connect(new InetSocketAddress(HOST, PORT), 500);
            socket = newSocket;
            out = newSocket.getOutputStream();
            helloSent = false;
            lastSkinSignature = null; // conexão nova: o app precisa da skin de novo
            startReader(newSocket);
        } catch (IOException e) {
            // The Rust app probably isn't running yet — quietly retry later.
            socket = null;
            out = null;
        }
    }

    /**
     * Thread leitora do canal reverso: só acumula linhas em
     * {@link #pendingCommands} (concorrente); quem executa é {@code
     * onClientTick}, na thread do cliente, onde a API do Baritone é segura.
     * Daemon pra não segurar o processo do jogo se a conexão ficar pendurada.
     */
    private static void startReader(Socket newSocket) {
        Thread reader = new Thread(() -> {
            try (BufferedReader in = new BufferedReader(
                    new InputStreamReader(newSocket.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = in.readLine()) != null) {
                    pendingCommands.add(line);
                }
            } catch (IOException e) {
                // Conexão caiu — a próxima tick detecta (o `send` falha) e
                // tenta reconectar.
            }
        }, "baritone-orchestrator-socket-reader");
        reader.setDaemon(true);
        reader.start();
    }

    private static boolean send(String json) {
        if (out == null) {
            // Conexão caiu no meio do tick (o envio anterior falhou): sem o
            // guard, o próximo `out.write` estoura NPE na thread do cliente —
            // a reconexão acontece no próximo tick, em `ensureConnected`.
            return false;
        }
        try {
            out.write((json + "\n").getBytes(StandardCharsets.UTF_8));
            out.flush();
            return true;
        } catch (IOException e) {
            socket = null;
            out = null;
            return false;
        }
    }
}
