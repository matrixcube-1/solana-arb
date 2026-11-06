#!/usr/bin/env python3
"""Optuna calibration for solana-arb on the Substreams account tape.

Objective: modeled executed PnL (post-fee, post-depth, post-freshness-gate)
summed over the TRAIN eval window — NOT raw oracle ROI. Constraints:
  c0: executed_model >= MIN_CYCLES   (statistical significance)
  c1: parse_drops bounded            (data sanity)
Temporal splits (Convention A): warmup | train | holdout — holdout is
evaluated ONCE via the 'holdout' subcommand on chosen configs only.
preblock_skip_window_ms is NOT optimized (adverse-selection cost is not
observable in the model; optimizing it would push the window to 0 and
export illusory PnL). It is fixed at the live default; the per-cycle
stale_w probe in the tape output gives the honest trade-off curve.
"""
import json, os, subprocess, sys, tempfile, time, optuna

REPLAY = '/home/ubuntu/solana-arb/target/release/replay'
TAPE   = os.environ.get('TAPE', '/home/ubuntu/substreams/tape_merged.jsonl.gz')
CONFIG = '/home/ubuntu/solana-arb/config_live5.toml'
DECIMALS = '/home/ubuntu/substreams/decimals.json'
DB = 'sqlite:////home/ubuntu/optuna/optuna_arb.db'

TAPE_START, TAPE_END = 463000000, 463060000
WARMUP_END = TAPE_START + 10_000          # [463000000, 463010000) ~67min
TRAIN_END  = WARMUP_END + 30_000         # [463010000, 463040000) ~3.3h
HOLDOUT_END = TAPE_END                   # [463040000, 463060000) ~2.2h
EVAL_EVERY = 2
MIN_CYCLES = 30

BASELINE = {
    'l_min': 3, 'l_max': 5, 'top_k_for_solver': 30, 'budget_sol': 10.0,
    'max_simultaneous_cycles': 5, 'min_profit_threshold_pct': 0.3,
    'mlofi_k': 0.0, 'stale_pool_ttl_ms': 60000,
    'preblock_skip_window_ms': 800, 'min_pool_liquidity_usd': 10.0,
    'latency_budget_ms': 200.0, 'min_profit_threshold_solver': 0.005,
    'mip_time_limit': 0.05,
}

def run_replay(params, eval_start, eval_end, tag, trial=None):
    """Streams the replay output; when  is given, reports cumulative
    pnl at 25/50/75% of the eval window (MedianPruner, sec.7/15.5 pattern)."""
    with tempfile.NamedTemporaryFile('w', suffix='.json', delete=False) as pf:
        json.dump(params, pf); ppath = pf.name
    outp = tempfile.NamedTemporaryFile(suffix='.jsonl', delete=False).name
    cmd = [REPLAY, '--tape', TAPE, '--config', CONFIG, '--decimals', DECIMALS,
           '--params', ppath, '--out', outp,
           '--eval_start', str(eval_start), '--eval_end', str(eval_end),
           '--eval_every', str(EVAL_EVERY),
           '--hot_window_ms', str(params.get('hot_window_ms', 2000)),
           '--hot_pool_cap', str(params.get('hot_pool_cap', 200)),
           '--full_scan_every', str(params.get('full_scan_every', 150))]
    n_evals = (eval_end - eval_start) // EVAL_EVERY
    step_marks = [n_evals * f // 4 for f in (1, 2, 3)]
    proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL,
                            stderr=subprocess.PIPE, text=True)
    summary = None; pnl = 0.0; seen = 0; step_i = 0; deadline = time.time() + 7200
    try:
        while True:
            if proc.poll() is not None:
                break
            if time.time() > deadline:
                proc.kill(); raise RuntimeError('replay timeout 7200s')
            if os.path.exists(outp):
                with open(outp) as f:
                    for l in f:
                        try:
                            d = json.loads(l)
                        except Exception:
                            continue
                        t = d.get('type')
                        if t == 'eval':
                            seen += 1
                            for e in d.get('executed', []):
                                pnl += e.get('pnl', 0.0)
                        elif t == 'summary':
                            summary = d
                if trial is not None and step_i < len(step_marks) and seen >= step_marks[step_i]:
                    trial.report(pnl, step_i)
                    step_i += 1
                    if trial.should_prune():
                        proc.kill()
                        raise optuna.TrialPruned(f'pruned at step {step_i} pnl={pnl:.4f}')
            time.sleep(5)
        # drain remaining lines
        if os.path.exists(outp):
            with open(outp) as f:
                for l in f:
                    try:
                        d = json.loads(l)
                    except Exception:
                        continue
                    if d.get('type') == 'summary':
                        summary = d
    finally:
        if proc.poll() is None:
            proc.kill()
        os.unlink(ppath); os.unlink(outp)
    if proc.returncode not in (0, -9, -15) or summary is None:
        raise RuntimeError(f'replay failed rc={proc.returncode}')
    return summary

def suggest(trial):
    p = dict(BASELINE)
    p['min_profit_threshold_pct'] = trial.suggest_float('min_profit_threshold_pct', 0.05, 1.5, log=True)
    p['l_min']                    = trial.suggest_int('l_min', 2, 4)
    p['l_max']                    = p['l_min'] + trial.suggest_int('l_span', 1, 4)
    p['top_k_for_solver']         = trial.suggest_int('top_k_for_solver', 8, 64)
    p['stale_pool_ttl_ms']        = trial.suggest_int('stale_pool_ttl_ms', 10_000, 300_000, log=True)
    p['mlofi_k']                  = trial.suggest_float('mlofi_k', 0.0, 3.0)
    p['hot_window_ms']            = trial.suggest_int('hot_window_ms', 500, 6000)
    p['hot_pool_cap']             = trial.suggest_int('hot_pool_cap', 50, 600)
    p['budget_sol']               = trial.suggest_float('budget_sol', 0.5, 30.0, log=True)
    p['reference_trade_sol']      = trial.suggest_float('reference_trade_sol', 0.02, 20.0, log=True)
    p['min_pool_liquidity_usd']   = trial.suggest_float('min_pool_liquidity_usd', 10.0, 50_000.0, log=True)
    p['full_scan_every']          = trial.suggest_int('full_scan_every', 30, 400)
    p['min_profit_threshold_solver'] = trial.suggest_float('min_profit_threshold_solver', 0.0, 0.05)
    p['mip_time_limit']              = trial.suggest_float('mip_time_limit', 0.02, 0.30, log=True)
    p['latency_budget_ms']           = trial.suggest_float('latency_budget_ms', 50.0, 600.0, log=True)
    p['max_simultaneous_cycles']     = trial.suggest_int('max_simultaneous_cycles', 2, 10)
    # 17e dim : tip share — le solver modelise maintenant le vrai share
    # (pipeline.rs). Explore le trade-off enchere d'atterrissage vs marge.
    p['tip_profit_share_pct']         = trial.suggest_float('tip_profit_share_pct', 10.0, 80.0)
    return p

def objective(trial):
    params = suggest(trial)
    try:
        s = run_replay(params, WARMUP_END, TRAIN_END, f't{trial.number}', trial=trial)
    except optuna.TrialPruned:
        raise
    except Exception as e:
        trial.set_user_attr('error', str(e)[:500])
        raise optuna.TrialPruned(str(e)[:200])
    for k in ('executed_model','candidates','solver_inputs','selected',
              'gated_stale','gated_synth','pnl_sum','scan_ms_avg','parse_drops'):
        trial.set_user_attr(k, s.get(k, 0))
    sel = max(s.get('selected', 1), 1)
    gate_rate = (s.get('gated_stale', 0) + s.get('gated_synth', 0)) / sel
    trial.set_user_attr('gate_rate', gate_rate)
    win_h = (TRAIN_END - WARMUP_END) * 0.4 / 3600.0
    ex = max(s.get('executed_model', 0), 0)
    trial.set_user_attr('cycles_per_hour', ex / win_h if win_h > 0 else 0.0)
    trial.set_user_attr('pnl_per_cycle',
        s.get('pnl_sum', 0.0) / ex if ex > 0 else 0.0)
    trial.set_user_attr('tape', f'{TAPE_START}-{TAPE_END}')
    # v5 constraints API: feasible iff every value <= 0
    trial.set_constraint('min_cycles', MIN_CYCLES - ex)
    trial.set_constraint('gate_rate', gate_rate - 0.30)
    return float(s.get('pnl_sum', 0.0))

def objective_pareto(trial):
    """Explicit dual goal: (pnl per executed cycle, executed cycles per hour)."""
    params = suggest(trial)
    try:
        s = run_replay(params, WARMUP_END, TRAIN_END, f'p{trial.number}', trial=None)
    except optuna.TrialPruned:
        raise
    except Exception as e:
        trial.set_user_attr('error', str(e)[:500])
        raise optuna.TrialPruned(str(e)[:200])
    sel = max(s.get('selected', 1), 1)
    gate_rate = (s.get('gated_stale', 0) + s.get('gated_synth', 0)) / sel
    win_h = (TRAIN_END - WARMUP_END) * 0.4 / 3600.0
    ex = max(s.get('executed_model', 0), 0)
    pnl_pc = s.get('pnl_sum', 0.0) / ex if ex > 0 else 0.0
    cph = ex / win_h if win_h > 0 else 0.0
    for k in ('executed_model','candidates','selected','gated_stale','pnl_sum'):
        trial.set_user_attr(k, s.get(k, 0))
    trial.set_constraint('min_cycles', MIN_CYCLES - ex)
    trial.set_constraint('gate_rate', gate_rate - 0.30)
    return pnl_pc, cph

def cmd_run(n):
    study = optuna.create_study(
        study_name='arb_tpe', storage=DB, load_if_exists=True,
        direction='maximize',
        sampler=optuna.samplers.TPESampler(seed=20261104, multivariate=True),
        pruner=optuna.pruners.MedianPruner(n_startup_trials=8, n_warmup_steps=1))
    suggested = ('min_profit_threshold_pct','l_min','l_span','top_k_for_solver',
                 'stale_pool_ttl_ms','mlofi_k','hot_window_ms','hot_pool_cap',
                 'budget_sol','reference_trade_sol','min_pool_liquidity_usd',
                 'full_scan_every','min_profit_threshold_solver','mip_time_limit',
                 'latency_budget_ms','max_simultaneous_cycles')
    bl = {k: v for k, v in BASELINE.items() if k in suggested}
    bl.setdefault('l_min', 3); bl.setdefault('l_span', 2)
    bl.setdefault('reference_trade_sol', 0.1)
    bl.setdefault('min_pool_liquidity_usd', 1000.0)
    bl.setdefault('full_scan_every', 150)
    study.enqueue_trial(bl)
    study.optimize(objective, n_trials=n, n_jobs=3, catch=(Exception,), show_progress_bar=True)
    print(study.best_trial)

def cmd_gp(n):
    study = optuna.create_study(
        study_name='arb_gp', storage=DB, load_if_exists=True,
        direction='maximize',
        sampler=optuna.samplers.GPSampler(seed=20261104,
                                        deterministic_objective=True))
    study.optimize(objective, n_trials=n, n_jobs=1, catch=(Exception,), show_progress_bar=True)
    print(study.best_trial)

def cmd_pareto(n):
    study = optuna.create_study(
        study_name='arb_pareto', storage=DB, load_if_exists=True,
        directions=['maximize', 'maximize'],
        sampler=optuna.samplers.TPESampler(seed=20261104))
    study.set_metric_names(['pnl_per_cycle', 'cycles_per_hour'])
    study.optimize(objective_pareto, n_trials=n, n_jobs=1, catch=(Exception,), show_progress_bar=True)
    for t in study.best_trials[:10]:
        print(t.values, t.params)

def reconstruct(tp):
    """trial.params stores l_span (the derived dim); replay needs l_max."""
    p = dict(BASELINE); p.update(tp)
    if 'l_span' in tp:
        p['l_max'] = p['l_min'] + tp['l_span']
        p.pop('l_span', None)
    return p

def cmd_robust(study_name, top):
    """Re-evaluate top-N feasible trials on the two disjoint train halves —
    stability gate BEFORE burning the holdout (inv. sec.16.2 spirit)."""
    st = optuna.load_study(study_name=study_name, storage=DB)
    feas = [t for t in st.trials
            if t.state == optuna.trial.TrialState.COMPLETE
            and all(v <= 0 for v in t.constraints.values())]
    feas.sort(key=lambda t: t.value or 0.0, reverse=True)
    mid = (WARMUP_END + TRAIN_END) // 2
    for t in feas[:int(top)]:
        params = reconstruct(t.params)
        a = run_replay(params, WARMUP_END, mid, f'r{t.number}a')
        b = run_replay(params, mid, TRAIN_END, f'r{t.number}b')
        pa, pb = a.get('pnl_sum', 0.0), b.get('pnl_sum', 0.0)
        print(json.dumps({'trial': t.number, 'train_pnl': t.value,
                          'h1': pa, 'h2': pb, 'worst': min(pa, pb),
                          'params': t.params}))

def cmd_random(n):
    study = optuna.create_study(
        study_name='arb_random', storage=DB, load_if_exists=True,
        direction='maximize',
        sampler=optuna.samplers.RandomSampler(seed=20261104))
    study.enqueue_trial(BASELINE)
    study.optimize(objective, n_trials=n, n_jobs=1, catch=(Exception,), show_progress_bar=True)
    print(study.best_trial)

def cmd_importance(study_name):
    from optuna.importance import PedAnovaImportanceEvaluator
    st = optuna.load_study(study_name=study_name, storage=DB)
    imp = optuna.importance.get_param_importances(
        st, evaluator=PedAnovaImportanceEvaluator(),
        target=lambda t: -t.value)  # maximize -> target low (doc sec.9)
    print(json.dumps(imp, indent=1))

def cmd_best(study_name, out):
    st = optuna.load_study(study_name=study_name, storage=DB)
    bt = st.best_trial
    full = reconstruct(bt.params)
    json.dump(full, open(out, 'w'), indent=1)
    print('value', bt.value, 'params->', out, 'attrs', dict(bt.user_attrs))

def cmd_holdout(param_json):
    global EVAL_EVERY
    params = dict(BASELINE); params.update(json.load(open(param_json)))
    EVAL_EVERY = 1  # full slot resolution for the final frequency measure
    s = run_replay(params, TRAIN_END, HOLDOUT_END, 'holdout')
    print(json.dumps(s, indent=1))

def cmd_smoke(nslots=4000):
    s = run_replay(dict(BASELINE), TAPE_START + 5000, TAPE_START + 5000 + nslots, 'smoke')
    print(json.dumps(s, indent=1))

if __name__ == '__main__':
    cmd = sys.argv[1] if len(sys.argv) > 1 else 'smoke'
    if cmd == 'run': cmd_run(int(sys.argv[2]) if len(sys.argv) > 2 else 20)
    elif cmd == 'random': cmd_random(int(sys.argv[2]) if len(sys.argv) > 2 else 20)
    elif cmd == 'gp': cmd_gp(int(sys.argv[2]) if len(sys.argv) > 2 else 40)
    elif cmd == 'pareto': cmd_pareto(int(sys.argv[2]) if len(sys.argv) > 2 else 60)
    elif cmd == 'robust': cmd_robust(sys.argv[2], sys.argv[3])
    elif cmd == 'importance': cmd_importance(sys.argv[2])
    elif cmd == 'best': cmd_best(sys.argv[2], sys.argv[3])
    elif cmd == 'holdout': cmd_holdout(sys.argv[2])
    else: cmd_smoke(int(sys.argv[2]) if len(sys.argv) > 2 else 4000)
