"""Env smoke/reproducibility tests (M6). Run: python rl/test_env.py"""

import numpy as np
try:
    from gymnasium.utils.env_checker import check_env as env_checker
except ImportError:  # gymnasium < 1.0
    from gymnasium.utils.pass_env_check import env_checker

from microautochess_env import MicroAutoChessEnv


def test_check_env():
    env = MicroAutoChessEnv(player_count=4, opponents="random")
    try:
        env_checker(env)
        print("check_env: PASS")
    finally:
        env.close()


def test_masked_random_episode_and_reproducibility():
    def run(seed):
        env = MicroAutoChessEnv(player_count=4, opponents="random")
        try:
            obs, _ = env.reset(seed=seed)
            rng = np.random.default_rng(1234)
            total_reward = 0.0
            placement = None
            steps = 0
            done = False
            while not done and steps < 100000:
                steps += 1
                legal = np.flatnonzero(env.action_masks())
                assert len(legal) > 0
                action = int(rng.choice(legal))
                obs, reward, terminated, truncated, info = env.step(action)
                total_reward += reward
                if terminated or truncated:
                    placement = info.get("placement")
                    done = True
            return total_reward, placement, steps
        finally:
            env.close()

    a = run(42)
    b = run(42)
    assert a == b, f"seeded episodes diverged: {a} vs {b}"
    assert a[1] is not None and 1 <= a[1] <= 4
    print(f"masked-random episode reproducible: reward={a[0]:.3f} placement={a[1]} steps={a[2]}")


if __name__ == "__main__":
    test_check_env()
    test_masked_random_episode_and_reproducibility()
    print("ALL ENV TESTS PASS")
