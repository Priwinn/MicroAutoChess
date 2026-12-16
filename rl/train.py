"""MaskablePPO smoke training vs frozen baseline bots (M6).

Hydra configuration lives in configs/conf (root config.yaml composing
game/{base,economy,combat,units,spells,traits,items,pve}, variant, env,
train, eval groups):
  python rl/train.py
  python rl/train.py train.timesteps=30000 train.envs=4 env.opponents=random train.out=rl/runs/smoke1
  python rl/train.py variant=pool game.poolSizes.COMMON=40

Logs a learning curve: masked-random baseline (before), periodic
deterministic evaluations on held-out seeds, and the final policy.
Saves final.zip (+ best.zip when improved) and summary.json.
"""

import json
from pathlib import Path

import hydra
from omegaconf import DictConfig, OmegaConf
from sb3_contrib import MaskablePPO
from sb3_contrib.common.wrappers import ActionMasker
from stable_baselines3.common.callbacks import BaseCallback
from stable_baselines3.common.env_util import DummyVecEnv, SubprocVecEnv
from stable_baselines3.common.monitor import Monitor

from evaluate import env_kwargs_from_cfg, evaluate
from microautochess_env import MicroAutoChessEnv

EVAL_SEED_BASE = 90000


class EvalCallback(BaseCallback):
    def __init__(self, env_kwargs, eval_every, eval_episodes, out_dir):
        super().__init__()
        self.env_kwargs = env_kwargs
        self.eval_every = eval_every
        self.eval_episodes = eval_episodes
        self.out_dir = Path(out_dir)
        self.history = []
        self.best_placement = float("inf")
        self._last_eval = 0

    def _on_step(self) -> bool:
        # num_timesteps (not n_calls): with SubprocVecEnv each call advances
        # n_envs timesteps.
        if self.num_timesteps - self._last_eval < self.eval_every:
            return True
        self._last_eval = self.num_timesteps
        result = evaluate(self.model, self.eval_episodes, EVAL_SEED_BASE, self.env_kwargs)
        entry = {"timesteps": int(self.num_timesteps), **result}
        self.history.append(entry)
        print(f"[eval @ {self.num_timesteps} steps] meanPlacement={result['meanPlacement']:.2f} "
              f"winRate={result['winRate']:.2f}", flush=True)
        if result["meanPlacement"] < self.best_placement:
            self.best_placement = result["meanPlacement"]
            self.model.save(str(self.out_dir / "best"))
            print(f"  new best -> {self.out_dir / 'best.zip'}", flush=True)
        return True


@hydra.main(version_base=None, config_path="../configs/conf", config_name="config")
def main(cfg: DictConfig):
    train_cfg = cfg.train
    timesteps = int(train_cfg.timesteps)
    seed = int(train_cfg.seed)
    out_dir = Path(train_cfg.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    env_kwargs = env_kwargs_from_cfg(cfg)
    eval_every = int(train_cfg.eval_every)
    eval_episodes = int(train_cfg.eval_episodes)
    envs = int(train_cfg.envs)

    print("Evaluating masked-random baseline on held-out seeds...")
    baseline = evaluate(None, eval_episodes, EVAL_SEED_BASE, env_kwargs)
    print(f"baseline: meanPlacement={baseline['meanPlacement']:.2f} winRate={baseline['winRate']:.2f}", flush=True)

    def make_env():
        env = MicroAutoChessEnv(**env_kwargs)
        env = Monitor(env)
        env = ActionMasker(env, lambda e: e.unwrapped.action_masks())
        return env

    vec_env = SubprocVecEnv([make_env for _ in range(envs)]) if envs > 1 else DummyVecEnv([make_env])
    model = MaskablePPO(
        "MlpPolicy", vec_env, verbose=0, seed=seed,
        policy_kwargs=dict(net_arch=list(train_cfg.policy.net_arch)),
        learning_rate=float(train_cfg.policy.learning_rate),
        batch_size=int(train_cfg.policy.batch_size),
        n_steps=max(256, int(train_cfg.policy.n_steps) // envs),
        gamma=float(train_cfg.policy.gamma),
    )

    callback = EvalCallback(env_kwargs, eval_every, eval_episodes, out_dir)
    model.learn(total_timesteps=timesteps, callback=callback)
    model.save(str(out_dir / "final"))

    final = evaluate(model, eval_episodes, EVAL_SEED_BASE, env_kwargs)
    print(f"final: meanPlacement={final['meanPlacement']:.2f} winRate={final['winRate']:.2f}")

    summary = {
        "config": OmegaConf.to_container(cfg, resolve=True),
        "evalSeedBase": EVAL_SEED_BASE,
        "baselineRandom": baseline,
        "curve": callback.history,
        "final": final,
        "improvedVsBaseline": final["meanPlacement"] < baseline["meanPlacement"],
    }
    (out_dir / "summary.json").write_text(json.dumps(summary, indent=2))
    print(f"Wrote {out_dir / 'summary.json'}  improvedVsBaseline={summary['improvedVsBaseline']}")
    vec_env.close()
    return 0 if summary["improvedVsBaseline"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
