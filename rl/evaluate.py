"""Evaluate a masked policy (or masked-random) over seeded episodes (M6).

Usage:
  python rl/evaluate.py --episodes 20 --seed-base 90000 --players 4 --opponents random
  python rl/evaluate.py --checkpoint rl/runs/smoke/final.zip --episodes 20 ...

Prints mean placement + win rate. With no checkpoint, samples uniformly
from the legal-action mask (the masked-random baseline).
"""

import argparse
import json

import numpy as np

from microautochess_env import MicroAutoChessEnv


def masked_argmax(model, obs, mask):
    """Deterministic action for MaskablePPO outside a VecEnv: argmax over masked logits."""
    import torch
    device = next(model.policy.parameters()).device
    with torch.no_grad():
        obs_t = torch.tensor(np.asarray(obs, dtype=np.float32), device=device).unsqueeze(0)
        dist = model.policy.get_distribution(obs_t)
        logits = dist.distribution.logits.clone()
        mask_t = torch.tensor(np.asarray(mask), device=device).unsqueeze(0)
        logits[mask_t == 0] = -1e9
        return int(logits.argmax(dim=-1).item())


def evaluate(model, episodes, seed_base, env_kwargs, deterministic=True, seed_offset=0):
    env_kwargs = {**env_kwargs, "max_episode_steps": env_kwargs.get("max_episode_steps", 3000)}
    env = MicroAutoChessEnv(**env_kwargs)
    placements = []
    try:
        for ep in range(episodes):
            seed = seed_base + seed_offset + ep
            obs, _ = env.reset(seed=seed)
            done = False
            placement = None
            steps = 0
            while not done and steps < env.max_episode_steps + 100:
                steps += 1
                if model is None:
                    mask = env.action_masks()
                    legal = np.flatnonzero(mask)
                    action = int(env.np_random.choice(legal)) if len(legal) else 0
                else:
                    action = masked_argmax(model, obs, env.action_masks())
                obs, _reward, terminated, truncated, info = env.step(action)
                if terminated or truncated:
                    placement = info.get("placement")
                    done = True
            placements.append(placement if placement is not None else env.player_count)
            print(f"  ep {ep + 1}/{episodes} seed={seed} placement={placements[-1]} steps={steps}", flush=True)
    finally:
        env.close()
    arr = np.array(placements, dtype=float)
    return {
        "episodes": episodes,
        "meanPlacement": float(arr.mean()),
        "winRate": float((arr == 1).mean()),
        "placements": [int(p) for p in placements],
    }


def load_model(checkpoint):
    from sb3_contrib import MaskablePPO
    return MaskablePPO.load(checkpoint)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--checkpoint", default=None)
    ap.add_argument("--episodes", type=int, default=20)
    ap.add_argument("--seed-base", type=int, default=90000)
    ap.add_argument("--players", type=int, default=4)
    ap.add_argument("--opponents", default="random")
    ap.add_argument("--config-path", default=None)
    args = ap.parse_args()

    model = load_model(args.checkpoint) if args.checkpoint else None
    kwargs = dict(player_count=args.players, opponents=args.opponents, config_path=args.config_path)
    result = evaluate(model, args.episodes, args.seed_base, kwargs)
    result["checkpoint"] = args.checkpoint
    result["env"] = {k: v for k, v in kwargs.items()}
    print(json.dumps(result, indent=2))
    return result


if __name__ == "__main__":
    main()
