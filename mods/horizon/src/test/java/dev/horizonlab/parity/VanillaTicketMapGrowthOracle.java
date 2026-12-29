package dev.horizonlab.parity;

import com.google.gson.JsonParser;
import it.unimi.dsi.fastutil.longs.Long2IntOpenHashMap;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import net.minecraft.SharedConstants;
import net.minecraft.core.SectionPos;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ChunkHolder;
import net.minecraft.server.level.DistanceManager;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.TicketStorage;

/**
 * The slots of {@code PlayerTicketTracker.toUpdateFromLevel} as one player moves. Each input line is the chunks
 * the player is in; a move is {@code ChunkMap.move}'s {@code removePlayer} and {@code addPlayer}, then the tracker's
 * {@code runAllUpdates}.
 */
public final class VanillaTicketMapGrowthOracle {
    private static final class Manager extends DistanceManager {
        Manager() {
            super(new TicketStorage(), Runnable::run, Runnable::run);
        }

        @Override
        protected boolean isChunkToRemove(final long node) {
            return false;
        }

        @Override
        protected ChunkHolder getChunk(final long node) {
            return null;
        }

        @Override
        protected ChunkHolder updateChunkScheduling(final long node, final int level, final ChunkHolder chunk, final int oldLevel) {
            return chunk;
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var theUnsafe = Class.forName("sun.misc.Unsafe").getDeclaredField("theUnsafe");
        theUnsafe.setAccessible(true);
        var unsafe = theUnsafe.get(null);
        // Only put in the manager's per-chunk sets.
        var player = (ServerPlayer) unsafe.getClass().getMethod("allocateInstance", Class.class).invoke(unsafe, ServerPlayer.class);
        var id = Entity.class.getDeclaredField("id");
        id.setAccessible(true);
        id.setInt(player, 1);
        var tracker = DistanceManager.class.getDeclaredField("playerTicketManager");
        tracker.setAccessible(true);
        var update = tracker.getType().getDeclaredMethod("runAllUpdates");
        update.setAccessible(true);
        var map = tracker.getType().getDeclaredField("toUpdateFromLevel");
        map.setAccessible(true);
        var slots = Long2IntOpenHashMap.class.getDeclaredField("n");
        slots.setAccessible(true);
        var rows = new ArrayList<String>();
        for (String line : Files.readAllLines(Path.of(args[0]))) {
            var manager = new Manager();
            SectionPos at = null;
            for (var element : JsonParser.parseString(line).getAsJsonArray()) {
                var chunk = element.getAsJsonArray();
                var to = SectionPos.of(chunk.get(0).getAsInt(), 4, chunk.get(1).getAsInt());
                if (at != null) {
                    manager.removePlayer(at, player);
                }
                manager.addPlayer(to, player);
                at = to;
                update.invoke(tracker.get(manager));
                rows.add(Integer.toString(slots.getInt(map.get(tracker.get(manager)))));
            }
        }
        Files.write(Path.of(args[1]), rows);
    }
}
