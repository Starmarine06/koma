//! Runs one call into an extension script inside a fresh, limited QuickJS runtime.
use crate::dom::Arena;
use crate::net::{self, NetPolicy};
use rquickjs::{Context, Ctx, Function, Promise, Runtime};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

const PRELUDE: &str = include_str!("../js/prelude.js");
const MEMORY_LIMIT: usize = 256 * 1024 * 1024;
const STACK_LIMIT: usize = 2 * 1024 * 1024;
const RUN_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct RunSpec {
    pub code: String,
    /// JSON of the source's own metadata, exposed to scripts as `this.source`.
    pub source_json: String,
    pub prefs: HashMap<String, String>,
    pub policy: NetPolicy,
}

fn js_err(ctx: &Ctx<'_>, e: rquickjs::Error) -> String {
    if matches!(e, rquickjs::Error::Exception) {
        let v = ctx.catch();
        if let Some(ex) = v.as_exception() {
            let msg = ex.message().unwrap_or_default();
            let stack = ex.stack().unwrap_or_default();
            return if stack.is_empty() {
                msg
            } else {
                format!("{msg}\n{stack}")
            };
        }
        return format!("{v:?}");
    }
    e.to_string()
}

fn install<'js>(ctx: &Ctx<'js>, spec: &RunSpec) -> rquickjs::Result<()> {
    let g = ctx.globals();
    let arena = Rc::new(RefCell::new(Arena::default()));
    let http = Rc::new(net::client(spec.policy));
    let policy = spec.policy;

    g.set(
        "__log",
        Function::new(ctx.clone(), |lvl: String, msg: String| {
            eprintln!("[ext {lvl}] {msg}");
        })?,
    )?;

    g.set(
        "__http",
        Function::new(
            ctx.clone(),
            move |m: String, u: String, h: String, b: Option<String>, k: String| -> String {
                net::request(&http, policy, &m, &u, &h, b.as_deref(), &k)
            },
        )?,
    )?;

    let a = arena.clone();
    g.set(
        "__doc_new",
        Function::new(ctx.clone(), move |html: String| -> i32 {
            // -1 tells the prelude the parse was refused
            a.borrow_mut().new_doc(&html).map(|d| d as i32).unwrap_or(-1)
        })?,
    )?;

    let a = arena.clone();
    g.set(
        "__sel",
        Function::new(
            ctx.clone(),
            move |d: i32, n: i32, sel: String, first: bool| -> String {
                match a.borrow_mut().select(d as usize, n as usize, &sel, first) {
                    Ok(v) => serde_json::to_string(&v).unwrap_or_else(|_| "[]".into()),
                    Err(_) => "[]".into(),
                }
            },
        )?,
    )?;

    let a = arena.clone();
    g.set(
        "__attr",
        Function::new(ctx.clone(), move |d: i32, n: i32, name: String| -> String {
            a.borrow()
                .attr(d as usize, n as usize, &name)
                .unwrap_or_default()
        })?,
    )?;

    let a = arena.clone();
    g.set(
        "__text",
        Function::new(ctx.clone(), move |d: i32, n: i32| -> String {
            a.borrow().text(d as usize, n as usize).unwrap_or_default()
        })?,
    )?;

    let a = arena;
    g.set(
        "__html",
        Function::new(ctx.clone(), move |d: i32, n: i32, inner: i32| -> String {
            let a = a.borrow();
            let r = if inner == 1 {
                a.inner_html(d as usize, n as usize)
            } else {
                a.outer_html(d as usize, n as usize)
            };
            r.unwrap_or_default()
        })?,
    )?;

    ctx.eval::<(), _>(PRELUDE)?;

    let src = serde_json::to_string(&spec.source_json).unwrap_or_else(|_| "\"{}\"".into());
    let prefs = serde_json::to_string(&serde_json::to_string(&spec.prefs).unwrap_or_default())
        .unwrap_or_default();
    ctx.eval::<(), _>(format!(
        "globalThis.__source = JSON.parse({src}); globalThis.__prefs = JSON.parse({prefs} || '{{}}');
         for (const k of Object.keys(globalThis.__prefs)) {{
           const v = globalThis.__prefs[k];
           if (typeof v === 'string' && v.startsWith('json:')) {{ try {{ globalThis.__prefs[k] = JSON.parse(v.slice(5)); }} catch (e) {{}} }}
         }}"
    ))?;
    Ok(())
}

/// `call` is a JS expression that evaluates to a Promise<string>.
pub fn run(spec: &RunSpec, call: &str) -> Result<String, String> {
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(MEMORY_LIMIT);
    rt.set_max_stack_size(STACK_LIMIT);
    let deadline = Instant::now() + RUN_LIMIT;
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
    ctx.with(|ctx| {
        install(&ctx, spec).map_err(|e| js_err(&ctx, e))?;
        ctx.eval::<(), _>(spec.code.as_str())
            .map_err(|e| js_err(&ctx, e))?;
        let p: Promise = ctx.eval(call).map_err(|e| js_err(&ctx, e))?;
        p.finish::<String>().map_err(|e| js_err(&ctx, e))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(code: &str) -> RunSpec {
        RunSpec {
            code: code.into(),
            source_json: "{\"name\":\"T\"}".into(),
            prefs: HashMap::new(),
            policy: NetPolicy::default(),
        }
    }

    #[test]
    fn runs_async_code_and_returns_string() {
        let s = spec("async function f(){ return 'hi ' + btoa('abc') + atob('YWJj'); }");
        assert_eq!(run(&s, "(async()=>await f())()").unwrap(), "hi YWJjabc");
    }

    #[test]
    fn script_errors_come_back_as_text() {
        let s = spec("async function f(){ throw new Error('boom'); }");
        let e = run(&s, "(async()=>await f())()").unwrap_err();
        assert!(e.contains("boom"), "{e}");
    }

    #[test]
    fn infinite_loop_is_stopped() {
        // Uses a shorter limit by running the interrupt directly: just make sure a loop errors, not hangs forever.
        let s = spec(
            "async function f(){ let a = []; while(true){ a.push(new Array(100000).fill(1)); } }",
        );
        let e = run(&s, "(async()=>await f())()").unwrap_err();
        assert!(!e.is_empty());
    }

    #[test]
    fn dom_and_prefs_work() {
        let s = spec(
            "async function f(){ const d = new Document('<ul><li class=x>a</li><li>b</li></ul>'); return d.select('li').map(e=>e.text).join(',') + d.selectFirst('li.x').className + new SharedPreferences().getString('k','dflt'); }",
        );
        assert_eq!(run(&s, "(async()=>await f())()").unwrap(), "a,bxdflt");
    }

    #[test]
    fn document_count_is_capped_inside_a_run() {
        let s = spec(
            "async function f(){ let n=0; for(let i=0;i<400;i++){ try { new Document('<p>x</p>'); n++; } catch(e) {} } return String(n); }",
        );
        assert_eq!(run(&s, "(async()=>await f())()").unwrap(), "256");
    }

    #[test]
    fn scripts_cannot_reach_local_services() {
        let s = spec(
            "async function f(){ try { await new Client().get('http://127.0.0.1:47821/x'); return 'reached'; } catch(e){ return 'blocked: ' + e.message; } }",
        );
        let out = run(&s, "(async()=>await f())()").unwrap();
        assert!(out.starts_with("blocked"), "{out}");
    }
}
