# `XR-AgentBench` (`Base-R` vs `xr v0.4.0` + `SKILL.md` + `xr mcp`)

Reproducible blind paired A/B evaluation harness comparing coding agents using **Base R (`Rscript --vanilla`)** against **`xr v0.4.0`** (Level 1 bare CLI vs Level 2 `xr-programming` skill + compound `xr check --fix --explain` / `xr mcp` tooling) across 8 ecological and statistical tasks (`40` hidden adversarial holdout checks + `N = 300,000` paired runtime benchmarks).

## Reproducing Pilot v1 / Level 1 (`Base-R` vs Bare `xr`)

1. **Materialize isolated sandboxes (before writing/exposing holdouts):**
   ```bash
   python3 benchmarks/agent_ab_pilot/tasks_catalog.py \
     --sandbox-root /tmp/xr_ab_pilot/sandboxes \
     --xr-bin "$(command -v xr)"
   ```
2. **Execute paired blind agents** over each `<sandbox_dir>` (reading only `TASK.md` and `smoke_test.sh`).
3. **Run the post-hoc adversarial holdout & runtime judge:**
   ```bash
   Rscript --vanilla benchmarks/agent_ab_pilot/holdout_judge.R /tmp/xr_ab_pilot "$(command -v xr)"
   ```
4. **Audit trajectories & compute exact paired statistics:**
   ```bash
   python3 benchmarks/agent_ab_pilot/analyze_traces.py \
     --pilot-root /tmp/xr_ab_pilot \
     --brain-dir "$HOME/.gemini/antigravity-cli/brain" \
     --json-out benchmarks/agent_ab_pilot/results_pilot_v040.json \
     --report-out docs/benchmarks/AGENT_AB_PILOT_V0_4_0.md
   ```

## Phase 2 External Frontier-Model Protocol (Devin `GPT-Astra` / `Claude` / `Codex`)

Use `external_bench_runner.py` to evaluate any external coding agent with the exact same blind tasks, `xr-programming` skill (`.agents/skills/xr-programming/SKILL.md`), and compound `xr mcp` / `xr check --fix --explain` workflow in two commands:

1. **Materialize paired blind sandboxes with `PROMPT.md`:**
   ```bash
   python3 benchmarks/agent_ab_pilot/external_bench_runner.py \
     --out-dir /tmp/xr_ab_external \
     --arm pair_skill_mcp
   ```
   (Optional: pass `.agents/mcp/xr-mcp.json` to your external agent if it supports stdio MCP.)
2. **After the external agent completes all sandboxes, score with the untouched judge:**
   ```bash
   python3 benchmarks/agent_ab_pilot/external_bench_runner.py \
     --score-manifest /tmp/xr_ab_external/manifest.json \
     --out-json /tmp/xr_ab_external/holdout_results.json
   ```

## `xr v0.5.0` Scientific Ergonomics (`T01`–`T10`)

- `nelder_mead_judge.R`: `T09` standalone Nelder-Mead + asymmetric niche MLE (`N = 50,000`).
- `t10_lbfgs_judge.R`: `T10` standalone two-loop L-BFGS + 2D `Matrix<Numeric!finite>` quadrature `(val, grad)` (`800k` kernel / `320k` MLE).
- `results_v050_scientific.json` & `docs/benchmarks/AGENT_AB_V0_5_0_SCIENTIFIC_ERGONOMICS.md`: full `v0.4.1` vs `v0.5.0` comparison.
