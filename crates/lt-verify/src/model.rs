// Tier 2: explicit-state model checking with shortest action traces.
// Ported from spikes/verify/src/model.ts.

use crate::ast::{ModelDecl, Package};
use crate::json::Json;
use crate::obligation::{Ce, Obligation, Status};
use crate::runtime::*;
use std::collections::BTreeSet;

fn has_fn(v: &Val) -> bool {
    match v {
        Val::Fn(_) | Val::IrFn(_) => true,
        Val::List(items) => items.iter().any(has_fn),
        Val::Map(entries) | Val::Dict(entries) => {
            entries.iter().any(|(k, v)| has_fn(k) || has_fn(v))
        }
        Val::Set(items) => items.iter().any(has_fn),
        Val::Struct { fields, .. } => fields.values().any(has_fn),
        Val::Variant { payload, .. } => payload.iter().any(has_fn),
        _ => false,
    }
}

struct ModelOutcome {
    status: Status,
    reason: Option<String>,
    counterexample: Ce,
    force_empty_called: bool,
}

#[derive(Clone)]
struct Node {
    state: Val,
    trace: Vec<Val>,
    depth: i64,
}

pub fn verify_model(pkg: &Package, rt: &mut Runtime, model: &ModelDecl, file: &str) -> Obligation {
    let qual = format!("{}.{}", pkg.name, model.name);
    let id = format!("{}#model", qual);
    let max_states = model.max_states.unwrap_or(100000);
    let max_depth = model.max_depth;

    rt.collecting = true;
    rt.called.clear();

    let result: Result<ModelOutcome, String> = (|| {
        let env = Env::new();
        let mut ctx = new_ctx(200000);
        // Compiled IR is authoritative: evaluate the synthetic model callback
        // functions lowered from `verify.model` into `IrProgram`. Lenient or
        // non-lowering fragments fall back to the AST expression evaluator.
        let use_ir = rt.ir.is_some();
        let init_val = if use_ir {
            crate::ir_interp::call_model_callback(rt, &model.name, "init", vec![], &mut ctx)?
        } else {
            eval_expr(&model.init, &env, rt, &mut ctx)?
        };
        let init_items = match init_val {
            Val::List(items) => items,
            _ => {
                return Ok(ModelOutcome {
                    status: Status::Unknown,
                    reason: Some("model_error".to_string()),
                    counterexample: Ce::Absent,
                    force_empty_called: true,
                })
            }
        };
        let actions_val = if use_ir {
            crate::ir_interp::call_model_callback(rt, &model.name, "actions", vec![], &mut ctx)?
        } else {
            eval_expr(&model.actions, &env, rt, &mut ctx)?
        };
        let actions_fn = match actions_val {
            v @ (Val::Fn(_) | Val::IrFn(_)) => v,
            _ => {
                return Ok(ModelOutcome {
                    status: Status::Unknown,
                    reason: Some("model_error".to_string()),
                    counterexample: Ce::Absent,
                    force_empty_called: true,
                })
            }
        };
        let step_val = if use_ir {
            crate::ir_interp::call_model_callback(rt, &model.name, "step", vec![], &mut ctx)?
        } else {
            eval_expr(&model.step, &env, rt, &mut ctx)?
        };
        let step_fn = match step_val {
            v @ (Val::Fn(_) | Val::IrFn(_)) => v,
            _ => {
                return Ok(ModelOutcome {
                    status: Status::Unknown,
                    reason: Some("model_error".to_string()),
                    counterexample: Ce::Absent,
                    force_empty_called: true,
                })
            }
        };
        let check_val = if use_ir {
            crate::ir_interp::call_model_callback(rt, &model.name, "check", vec![], &mut ctx)?
        } else {
            eval_expr(&model.check, &env, rt, &mut ctx)?
        };
        let check_fn = match check_val {
            v @ (Val::Fn(_) | Val::IrFn(_)) => v,
            _ => {
                return Ok(ModelOutcome {
                    status: Status::Unknown,
                    reason: Some("model_error".to_string()),
                    counterexample: Ce::Absent,
                    force_empty_called: true,
                })
            }
        };

        let mut queue: Vec<Node> = Vec::new();
        let mut visited: BTreeSet<String> = BTreeSet::new();
        for s in init_items {
            if has_fn(&s) {
                return Err("model state cannot contain a procedure".to_string());
            }
            let key = canonical(&s);
            if !visited.contains(&key) {
                visited.insert(key);
                queue.push(Node {
                    state: s,
                    trace: Vec::new(),
                    depth: 0,
                });
            }
        }

        let mut head = 0usize;
        let mut limit_reason: Option<String> = None;
        while head < queue.len() {
            let node = queue[head].clone();
            head += 1;
            let mut cctx = new_ctx(50000);
            let chk = call_callable(&check_fn, vec![node.state.clone()], rt.ir, rt, &mut cctx)?;
            match chk {
                Val::Bool(true) => {}
                Val::Bool(false) => {
                    let trace: Vec<Json> =
                        node.trace.iter().map(|v| Json::Str(pretty(v))).collect();
                    let ce = Json::obj(vec![
                        ("trace", Json::Arr(trace)),
                        ("state", value_to_json(&node.state)),
                        ("violated_check", Json::Str(format!("{}_check", qual))),
                    ]);
                    return Ok(ModelOutcome {
                        status: Status::Failed,
                        reason: None,
                        counterexample: Ce::Value(ce),
                        force_empty_called: false,
                    });
                }
                _ => return Err("model check must return Bool".to_string()),
            }
            let mut actx = new_ctx(50000);
            let acts = call_callable(&actions_fn, vec![node.state.clone()], rt.ir, rt, &mut actx)?;
            let act_items = match acts {
                Val::List(items) => items,
                _ => return Err("model actions must return List".to_string()),
            };
            if let Some(md) = max_depth {
                if node.depth >= md && !act_items.is_empty() {
                    if limit_reason.is_none() {
                        limit_reason = Some("limit: max_depth".to_string());
                    }
                    continue;
                }
            }
            for a in act_items {
                let mut sctx = new_ctx(50000);
                let nxt = call_callable(
                    &step_fn,
                    vec![node.state.clone(), a.clone()],
                    rt.ir,
                    rt,
                    &mut sctx,
                )?;
                let next_state = match nxt {
                    Val::Variant {
                        ty,
                        variant,
                        payload,
                    } if ty == "Option" => match variant.as_str() {
                        "None" => None,
                        "Some" => payload.get(0).cloned(),
                        _ => return Err("model step must return Option<State>".to_string()),
                    },
                    _ => return Err("model step must return Option<State>".to_string()),
                };
                let next_state = match next_state {
                    Some(s) => s,
                    None => continue,
                };
                if has_fn(&next_state) {
                    return Err("model state cannot contain a procedure".to_string());
                }
                let key = canonical(&next_state);
                if visited.contains(&key) {
                    continue;
                }
                if visited.len() as i64 >= max_states {
                    if limit_reason.is_none() {
                        limit_reason = Some("limit: max_states".to_string());
                    }
                    break;
                }
                visited.insert(key);
                let mut trace = node.trace.clone();
                trace.push(a);
                queue.push(Node {
                    state: next_state,
                    trace,
                    depth: node.depth + 1,
                });
            }
        }

        if let Some(lr) = limit_reason {
            Ok(ModelOutcome {
                status: Status::Unknown,
                reason: Some(lr),
                counterexample: Ce::Absent,
                force_empty_called: false,
            })
        } else {
            Ok(ModelOutcome {
                status: Status::Proven,
                reason: None,
                counterexample: Ce::Absent,
                force_empty_called: false,
            })
        }
    })();

    rt.collecting = false;
    let called: Vec<String> = rt.called.iter().cloned().collect();

    let mut ob = Obligation::base(
        &id,
        &qual,
        "model",
        Some(file),
        Some(model.line),
        Status::Unknown,
    );
    match result {
        Ok(outcome) => {
            ob.status = outcome.status;
            ob.reason = outcome.reason;
            ob.counterexample = outcome.counterexample;
            let called_final = if outcome.force_empty_called {
                Vec::new()
            } else {
                called
            };
            ob.model_only = Some(called_final.is_empty());
            ob.called_procedures = Some(called_final);
        }
        Err(msg) => {
            let fuel = msg.contains("fuel exhausted")
                || msg.contains("step limit")
                || msg.contains("depth exceeded");
            let unsupported = msg.starts_with(crate::runtime::UNSUPPORTED_CONSTRUCT);
            ob.status = Status::Unknown;
            ob.reason = Some(if unsupported {
                "unknown: unsupported-construct".to_string()
            } else if fuel {
                "unknown: fuel".to_string()
            } else {
                "model_error".to_string()
            });
            ob.model_only = Some(called.is_empty());
            ob.called_procedures = Some(called);
        }
    }
    ob
}
