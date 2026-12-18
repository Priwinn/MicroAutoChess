"""Evaluate a masked policy (or masked-random) over seeded episodes (M6).

Hydra config (root configs/conf/config.yaml composing game/env/train/eval groups):
  python rl/evaluate.py
  python rl/evaluate.py eval.episodes=20 eval.seed_base=90000 env.opponents=random
  python rl/evaluate.py eval.checkpoint=rl/runs/smoke/final.zip variant=pool

Prints mean placement + win rate. With no checkpoint, samples uniformly
from the legal-action mask (the masked-random baseline).
"""

import json

import hydra
import numpy as np
from omegaconf import DictConfig, OmegaConf

from microautochess_env import MicroAutoChessEnv


def env_kwargs_from_cfg(cfg: DictConfig) -> dict:
    """Build MicroAutoChessEnv kwargs from Hydra cfg (env + composed game)."""
    env_cfg = cfg.env
    config_path = env_cfg.get("config_path", None)
    game = OmegaConf.to_container(cfg.game, resolve=True)
    config_json = None if config_path else json.dumps(game)
    return dict(
        player_count=int(env_cfg.player_count),
        opponents=str(env_cfg.opponents),
        learner_seat=int(env_cfg.learner_seat),
        config_path=config_path,
        config_json=config_json,
        max_episode_steps=int(env_cfg.max_episode_steps),
        host_bin=env_cfg.get("host_bin", None),
    )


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


@hydra.main(version_base=None, config_path="../configs/conf", config_name="config")
def main(cfg: DictConfig):
    eval_cfg = cfg.eval
    checkpoint = eval_cfg.get("checkpoint", None)
    model = load_model(checkpoint) if checkpoint else None
    kwargs = env_kwargs_from_cfg(cfg)
    result = evaluate(model, int(eval_cfg.episodes), int(eval_cfg.seed_base), kwargs)
    result["checkpoint"] = checkpoint
    result["env"] = {k: v for k, v in kwargs.items() if k != "config_json"}
    print(json.dumps(result, indent=2))
    return result


if __name__ == "__main__":
    main()
