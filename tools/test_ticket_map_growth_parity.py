#!/usr/bin/env python3
"""Compare how large the map that queues player tickets grows as a player moves.

Its size decides the order chunks load and are decorated in, and it never shrinks. A real DistanceManager is
given the player's moves, and its map's slots are read after each; Horizon's DecorationOrder is given the same.
"""
import json
import random

try:
    from . import lab, oracle_harness as harness
except ImportError:
    import lab
    import oracle_harness as harness


def cases():
    """The chunks one player is in, in order."""
    yield [(0, 0), (1, 0), (1, 1), (0, 0), (0, 0)]
    yield [(-33, 4), (-73, -27), (-73, -26)]  # a long jump, then a step
    yield [(5, 5), (5000, -5000), (5, 5)]
    # Every distance over which the two areas come apart: straight, diagonal and lopsided.
    for dx, dz in ((1, 0), (0, -1), (1, 1), (-1, 2), (3, 1)):
        for distance in range(1, 70):
            yield [(7, -9), (7 + dx * distance, -9 + dz * distance)]
    rng = random.Random(0x5449434B)
    for reach in (4, 20, 40, 90):
        for _ in range(12):
            at, path = (rng.randint(-500, 500), rng.randint(-500, 500)), []
            for _ in range(8):
                path.append(at)
                at = (at[0] + rng.randint(-reach, reach), at[1] + rng.randint(-reach, reach))
            yield path


CASES = list(cases())


def make_input(build):
    path = build / 'inputs.jsonl'
    path.write_text(''.join(json.dumps(case) + '\n' for case in CASES), encoding='utf-8')
    return path, len(CASES)


if __name__ == '__main__':
    harness.differential(
        'ticket-map-growth-parity', 'VanillaTicketMapGrowthOracle', 'ticket_map_growth_probe', make_input,
        'Slots of DistanceManager.PlayerTicketTracker.toUpdateFromLevel after each move of one player, for '
        'steps, jumps over every distance to 69 chunks and random paths. Excludes several players and the '
        'order the queued tickets are then run in.',
        sources=[lab.ROOT / 'crates/horizon-world/src/worldgen/decoration_order.rs'],
        expected_lines=sum(map(len, CASES)))
