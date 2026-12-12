"""MaskablePPO smoke training vs frozen C# baseline bots (M6).

Usage:
  python rl/train.py --timesteps 30000 --players 4 --opponents random --out rl/runs/smoke1

Logs a learning curve: masked-random baseline (before), periodic
deterministic evaluations on held-out seeds, and the final policy.
Saves final.zip (+ best.zip when improved) and summary.json.
"""

import argparse
import json
from pathlib import Path

from sb3_contrib import MaskablePPO
from sb3_contrib.common.wrappers import ActionMasker
from stable_baselines3.common.callbacks import BaseCallback
from stable_baselines3.common.env_util import DummyVecEnv, SubprocVecEnv
from stable_baselines3.common.monitor import Monitor

from evaluate import evaluate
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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--timesteps", type=int, default=30000)
    ap.add_argument("--players", type=int, default=4)
    ap.add_argument("--opponents", default="random")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--out", default="rl/runs/smoke1")
    ap.add_argument("--eval-every", type=int, default=7500)
    ap.add_argument("--eval-episodes", type=int, default=10)
    ap.add_argument("--config-path", default=None)
    ap.add_argument("--envs", type=int, default=1)
    args = ap.parse_args()

    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    env_kwargs = dict(player_count=args.players, opponents=args.opponents, config_path=args.config_path)

    print("Evaluating masked-random baseline on held-out seeds...")
    baseline = evaluate(None, args.eval_episodes, EVAL_SEED_BASE, env_kwargs)
    print(f"baseline: meanPlacement={baseline['meanPlacement']:.2f} winRate={baseline['winRate']:.2f}", flush=True)

    def make_env():
        env = MicroAutoChessEnv(**env_kwargs)
        env = Monitor(env)
        env = ActionMasker(env, lambda e: e.unwrapped.action_masks())
        return env

    vec_env = SubprocVecEnv([make_env for _ in range(args.envs)]) if args.envs > 1 else DummyVecEnv([make_env])
    model = MaskablePPO(
        "MlpPolicy", vec_env, verbose=0, seed=args.seed,
        policy_kwargs=dict(net_arch=[256, 256]),
        learning_rate=3e-4, batch_size=256, n_steps=max(256, 1024 // args.envs), gamma=0.99,
    )

    callback = EvalCallback(env_kwargs, args.eval_every, args.eval_episodes, out_dir)
    model.learn(total_timesteps=args.timesteps, callback=callback)
    model.save(str(out_dir / "final"))

    final = evaluate(model, args.eval_episodes, EVAL_SEED_BASE, env_kwargs)
    print(f"final: meanPlacement={final['meanPlacement']:.2f} winRate={final['winRate']:.2f}")

    summary = {
        "args": vars(args),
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
