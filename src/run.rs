//! Runs a script on its own thread and streams what it produces.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use rquickjs::context::EvalOptions;
use rquickjs::convert::List;
use rquickjs::function::IntoArgs;
use rquickjs::promise::PromiseState;
use rquickjs::{
    ArrayBuffer, CatchResultExt, CaughtError, Context, Ctx, FromJs, Function, IntoJs, Object,
    Persistent, Promise, Runtime, TypedArray, Value as JsValue, qjs,
};

use crate::compile::{HOOKS, Language, Script, compile};
use crate::fetch::{self, fetch};
use crate::output::{Body, Entry, Exception, Level, Value};

const PRELUDE: &str = include_str!("prelude.js");
/// File name of the user's code in stack traces.
const SCRIPT_NAME: &str = "script.js";

const MAX_EVENTS: usize = 10_000;
const MAX_OUTPUT_BYTES: usize = 32 << 20;
const JS_MEMORY: usize = 256 << 20;
const JS_STACK: usize = 8 << 20;
/// Has to hold the JS stack and the parser, which recurses without a limit of its own.
const THREAD_STACK: usize = 256 << 20;

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub language: Language,
    /// Report the value of each top-level expression.
    pub auto_log: bool,
    /// Also report top-level expressions whose value is `undefined`.
    pub show_undefined: bool,
    /// Longest the script may run without returning to the event loop.
    pub time_limit: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Entry(Entry),
    /// `console.clear()`.
    Clear,
    /// Always the last event.
    Finished {
        outcome: Outcome,
        /// Compiling, running and waiting for timers.
        elapsed: Duration,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing left to run. The script may still have thrown.
    Completed,
    TimedOut,
    TooMuchOutput,
}

/// A script in progress. Dropping it stops the script.
pub struct Run {
    events: Receiver<Event>,
    inbox: Sender<Message>,
}

/// What the script's thread waits for besides its timers.
enum Message {
    Stop,
    Fetched(Fetched),
}

struct Fetched {
    /// The number `prelude.js` gave the request.
    id: u32,
    result: Result<fetch::Response, String>,
}

impl Drop for Run {
    fn drop(&mut self) {
        // Fails when the script already finished.
        let _ = self.inbox.send(Message::Stop);
    }
}

impl Run {
    /// `wake` is called from the script's thread after each event.
    pub fn start(source: String, options: Options, wake: impl Fn() + Send + 'static) -> Self {
        let (sender, events) = mpsc::channel();
        let (to_inbox, inbox) = mpsc::channel();
        let run = Self {
            events,
            inbox: to_inbox.clone(),
        };

        let events = sender.clone();
        let script_thread = move || {
            let started = Instant::now();
            let deliver = move |event| {
                // Fails when the run was dropped, and then nobody needs the event.
                if events.send(event).is_ok() {
                    wake();
                }
            };
            let host = Rc::new(Host {
                deliver: Box::new(deliver),
                inbox,
                to_inbox,
                fetched: RefCell::default(),
                time_limit: options.time_limit,
                turn_started: Cell::new(Instant::now()),
                events: Cell::new(0),
                bytes: Cell::new(0),
                stopped: Cell::new(None),
            });
            let ran = panic::catch_unwind(AssertUnwindSafe(|| execute(&source, &options, &host)));
            if ran.is_err() {
                host.send(failure("InternalError", "the playground crashed", None));
            }
            let outcome = host.stopped.get().unwrap_or(Outcome::Completed);
            let elapsed = started.elapsed();
            (host.deliver)(Event::Finished { outcome, elapsed });
        };
        let spawned = thread::Builder::new()
            .name("script".into())
            .stack_size(THREAD_STACK)
            .spawn(script_thread);
        if let Err(error) = spawned {
            let message = format!("could not start a thread: {error}");
            let _ = sender.send(failure("InternalError", &message, None));
            let _ = sender.send(Event::Finished {
                outcome: Outcome::Completed,
                elapsed: Duration::ZERO,
            });
        }
        run
    }

    /// Events that arrived since the last call. Never blocks.
    pub fn poll(&self) -> impl Iterator<Item = Event> {
        self.events.try_iter()
    }

    /// Waits for the next event. `None` after `Finished`.
    pub fn next(&self) -> Option<Event> {
        self.events.recv().ok()
    }
}

fn failure(name: &str, message: &str, line: Option<u32>) -> Event {
    Event::Entry(Entry {
        line,
        level: Level::Error,
        depth: 0,
        body: Body::Uncaught(Value::Error(Exception {
            name: name.into(),
            message: message.into(),
            stack: Vec::new(),
            properties: Vec::new(),
        })),
    })
}

/// What the script's thread shares with the callbacks it hands to QuickJS.
struct Host {
    deliver: Box<dyn Fn(Event)>,
    inbox: Receiver<Message>,
    /// For the threads that wait for a response.
    to_inbox: Sender<Message>,
    /// Responses the script has not seen yet.
    fetched: RefCell<VecDeque<Fetched>>,
    time_limit: Duration,
    turn_started: Cell<Instant>,
    events: Cell<usize>,
    bytes: Cell<usize>,
    /// Set when the script must not run any further.
    stopped: Cell<Option<Outcome>>,
}

impl Host {
    fn send(&self, event: Event) {
        if self.stopped.get().is_some() {
            return;
        }
        if self.events.get() == MAX_EVENTS || self.bytes.get() > MAX_OUTPUT_BYTES {
            self.stopped.set(Some(Outcome::TooMuchOutput));
            return;
        }
        self.events.set(self.events.get() + 1);
        (self.deliver)(event);
    }

    /// Ends the run because the engine itself does not work any more.
    fn fail(&self, message: &str) {
        self.send(failure("InternalError", message, None));
        if self.stopped.get().is_none() {
            self.stopped.set(Some(Outcome::Completed));
        }
    }

    fn emit(&self, json: &str) {
        self.bytes.set(self.bytes.get() + json.len());
        let entry = serde_json::from_str(json).expect("the prelude encodes valid entries");
        self.send(Event::Entry(entry));
    }

    /// QuickJS asks this every few thousand operations.
    fn must_stop(&self) -> bool {
        self.inbox
            .try_iter()
            .for_each(|message| self.receive(message));
        if self.stopped.get().is_none() && self.turn_started.get().elapsed() > self.time_limit {
            self.stopped.set(Some(Outcome::TimedOut));
        }
        self.stopped.get().is_some()
    }

    fn receive(&self, message: Message) {
        match message {
            Message::Stop if self.stopped.get().is_none() => {
                self.stopped.set(Some(Outcome::Completed));
            }
            Message::Stop => {}
            Message::Fetched(fetched) => self.fetched.borrow_mut().push_back(fetched),
        }
    }

    /// Waits for a response, but not longer than until the next timer is due. Returns early when
    /// the run is dropped.
    fn wait(&self, next_timer: Option<Duration>) {
        if self.fetched.borrow().is_empty() {
            let message = match next_timer {
                Some(delay) => self.inbox.recv_timeout(delay).ok(),
                None => self.inbox.recv().ok(),
            };
            if let Some(message) = message {
                self.receive(message);
            }
        }
        self.turn_started.set(Instant::now());
    }

    fn fetch(&self, id: u32, request: &str, body: Option<Vec<u8>>) {
        // Unlike other work, a request that was sent cannot be taken back.
        if self.must_stop() {
            return;
        }
        let request = serde_json::from_str(request).expect("the prelude encodes valid requests");
        let inbox = self.to_inbox.clone();
        let answer = move |result| {
            // Fails when the run is over, and then nobody needs the response.
            let _ = inbox.send(Message::Fetched(Fetched { id, result }));
        };
        let refuse = answer.clone();
        let spawned = thread::Builder::new()
            .name("fetch".into())
            .spawn(move || answer(fetch(request, body)));
        if let Err(error) = spawned {
            refuse(Err(format!("could not start a thread: {error}")));
        }
    }
}

fn execute(source: &str, options: &Options, host: &Rc<Host>) {
    let script = match compile(source, options.language, options.auto_log) {
        Ok(script) => Rc::new(script),
        Err(errors) => {
            for error in errors {
                host.send(failure("SyntaxError", &error.message, Some(error.line)));
            }
            return;
        }
    };
    host.turn_started.set(Instant::now());
    if let Err(message) = run(&script, options, host) {
        host.fail(&message);
    }
}

/// Fails when the engine has no memory left to report an error the usual way.
fn run(script: &Rc<Script>, options: &Options, host: &Rc<Host>) -> Result<(), String> {
    let runtime = Runtime::new().map_err(|error| error.to_string())?;
    runtime.set_memory_limit(JS_MEMORY);
    runtime.set_max_stack_size(JS_STACK);
    runtime.set_interrupt_handler(Some(Box::new({
        let host = host.clone();
        move || host.must_stop()
    })));

    let realm = new_realm(&runtime)?;
    let global = realm.with(|ctx| Persistent::save(&ctx, ctx.globals()));
    let prelude = new_realm(&runtime)?.with(|ctx| {
        let install = || {
            let install: Function = ctx.eval(PRELUDE)?;
            let settings = Object::new(ctx.clone())?;
            settings.set("hooks", HOOKS)?;
            settings.set("scriptName", SCRIPT_NAME)?;
            settings.set("showUndefined", options.show_undefined)?;
            let callbacks = callbacks(&ctx, script, host)?;
            install.call((global.restore(&ctx)?, callbacks, settings))
        };
        let prelude: Object = explain(&ctx, install())?;
        Ok::<_, String>(Persistent::save(&ctx, prelude))
    })?;

    runtime.set_host_promise_rejection_tracker(Some(Box::new({
        let prelude = prelude.clone();
        let host = host.clone();
        move |ctx, promise, reason, is_handled| {
            let tracked = Prelude::restore(&ctx, prelude.clone())
                .and_then(|prelude| prelude.call("rejected", (promise, reason, is_handled)));
            if let Err(message) = explain::<()>(&ctx, tracked) {
                host.fail(&message);
            }
        }
    })));
    realm.with(|ctx| {
        let finished = Prelude::restore(&ctx, prelude)
            .and_then(|prelude| event_loop(&ctx, &prelude, &script.code, host));
        explain(&ctx, finished)
    })
}

fn new_realm(runtime: &Runtime) -> Result<Context, String> {
    let realm = Context::full(runtime).map_err(|error| error.to_string())?;
    // `Context::full` leaves out DOMException. SAFETY: the context is alive and not in use.
    unsafe { qjs::JS_AddIntrinsicDOMException(realm.as_raw().as_ptr()) };
    Ok(realm)
}

fn explain<T>(ctx: &Ctx, result: rquickjs::Result<T>) -> Result<T, String> {
    result.catch(ctx).map_err(|error| match error {
        CaughtError::Exception(exception) => exception.message().unwrap_or_default(),
        CaughtError::Error(error) => error.to_string(),
        // QuickJS throws `null` when it cannot even allocate the error.
        CaughtError::Value(_) => "out of memory".into(),
    })
}

fn event_loop<'js>(
    ctx: &Ctx<'js>,
    prelude: &Prelude<'js>,
    code: &str,
    host: &Host,
) -> rquickjs::Result<()> {
    let mut options = EvalOptions::default();
    options.strict = false;
    options.promise = true;
    options.filename = Some(SCRIPT_NAME.into());
    let report = || prelude.call::<_, ()>("threw", (ctx.catch(),));
    match ctx.eval_with_options::<Promise, _>(code, options) {
        Ok(script) => prelude.call("scriptStarted", (script,))?,
        Err(_) => report()?,
    }
    loop {
        while !host.must_stop() {
            match run_job(ctx) {
                Ok(true) => {}
                Ok(false) => break,
                Err(_) => report()?,
            }
        }
        // A stopped script must not wait for the timers it left behind.
        if host.must_stop() {
            return Ok(());
        }
        prelude.call::<_, ()>("reportRejections", ())?;
        let next_timer: Option<f64> = prelude.call("nextTimer", ())?;
        if next_timer.is_none() && !prelude.call::<_, bool>("isFetching", ())? {
            return Ok(());
        }
        host.wait(next_timer.map(|delay| Duration::from_secs_f64(delay / 1000.0)));
        if host.must_stop() {
            return Ok(());
        }
        let fetched = host.fetched.borrow_mut().pop_front();
        let ran = match fetched {
            Some(fetched) => deliver(ctx, prelude, fetched),
            None => prelude.call("runTimer", ()),
        };
        if ran.is_err() {
            report()?;
        }
    }
}

fn deliver<'js>(
    ctx: &Ctx<'js>,
    prelude: &Prelude<'js>,
    Fetched { id, result }: Fetched,
) -> rquickjs::Result<()> {
    let response = match result {
        Ok(response) => response,
        Err(reason) => return prelude.call("fetchFailed", (id, reason)),
    };
    // A copy, because only memory of the engine counts towards the limit of the script.
    let Ok(body) = ArrayBuffer::new_copy(ctx.clone(), &response.body) else {
        ctx.catch();
        return prelude.call("fetchFailed", (id, "the response does not fit in memory"));
    };
    let head = serde_json::to_string(&response.head).expect("a response head is valid JSON");
    prelude.call("responded", (id, head, body))
}

/// Runs one microtask. Returns whether there was one.
fn run_job(ctx: &Ctx) -> rquickjs::Result<bool> {
    let mut job_ctx = ptr::null_mut();
    // SAFETY: the context is alive and this thread holds the runtime lock while a `Ctx` exists.
    let ran = unsafe {
        qjs::JS_ExecutePendingJob(qjs::JS_GetRuntime(ctx.as_raw().as_ptr()), &mut job_ctx)
    };
    match ran {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(rquickjs::Error::Exception),
    }
}

/// The object `prelude.js` returns.
struct Prelude<'js>(Object<'js>);

impl<'js> Prelude<'js> {
    fn restore(ctx: &Ctx<'js>, saved: Persistent<Object<'static>>) -> rquickjs::Result<Self> {
        saved.restore(ctx).map(Self)
    }

    fn call<A: IntoArgs<'js>, R: FromJs<'js>>(&self, name: &str, args: A) -> rquickjs::Result<R> {
        self.0.get::<_, Function>(name)?.call(args)
    }
}

/// What `prelude.js` cannot do from JS.
fn callbacks<'js>(
    ctx: &Ctx<'js>,
    script: &Rc<Script>,
    host: &Rc<Host>,
) -> rquickjs::Result<Object<'js>> {
    let callbacks = Object::new(ctx.clone())?;
    let set =
        |name: &str, function: rquickjs::Result<Function<'js>>| callbacks.set(name, function?);

    let output = host.clone();
    let emit = move |json: String| output.emit(&json);
    set("emit", Function::new(ctx.clone(), emit))?;

    let output = host.clone();
    let clear = move || output.send(Event::Clear);
    set("clear", Function::new(ctx.clone(), clear))?;

    let network = host.clone();
    let send = move |id: u32, request: String, body: Option<TypedArray<u8>>| {
        let body = body.map(|body| to_vec(&body));
        network.fetch(id, &request, body);
    };
    set("fetch", Function::new(ctx.clone(), send))?;
    let utf8 = |ctx: Ctx<'js>, text: String| TypedArray::new(ctx, text);
    set("utf8", Function::new(ctx.clone(), utf8))?;
    let text = |bytes: TypedArray<u8>| {
        let bytes = to_vec(&bytes);
        let text = String::from_utf8_lossy(&bytes);
        text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned()
    };
    set("text", Function::new(ctx.clone(), text))?;

    let script = script.clone();
    let source_line = move |line, column| script.source_line(line, column);
    set("sourceLine", Function::new(ctx.clone(), source_line))?;

    let show = |json: String| {
        let value: Value = serde_json::from_str(&json).expect("the prelude encodes valid values");
        value.to_string()
    };
    set("show", Function::new(ctx.clone(), show))?;
    set("className", Function::new(ctx.clone(), class_name))?;
    set("proxyTarget", Function::new(ctx.clone(), proxy_target))?;
    set("promise", Function::new(ctx.clone(), promise))?;
    Ok(callbacks)
}

fn to_vec(array: &TypedArray<u8>) -> Vec<u8> {
    // SAFETY: no JS runs before the borrow ends, so nothing can detach or resize the buffer.
    unsafe { array.as_bytes() }.unwrap_or_default().to_vec()
}

/// The built-in class of an object, which a script cannot fake.
fn class_name<'js>(ctx: Ctx<'js>, value: JsValue<'js>) -> rquickjs::Result<JsValue<'js>> {
    if value.is_proxy() {
        return "Proxy".into_js(&ctx);
    }
    let raw = ctx.as_raw().as_ptr();
    // SAFETY: the context and the value are alive. The atom is owned here and freed once.
    unsafe {
        let class = qjs::JS_GetClassID(value.as_raw());
        let atom = qjs::JS_GetClassName(qjs::JS_GetRuntime(raw), class);
        let name = qjs::JS_AtomToValue(raw, atom);
        qjs::JS_FreeAtom(raw, atom);
        Ok(JsValue::from_raw(ctx, name))
    }
}

/// `null` when the proxy was revoked.
fn proxy_target<'js>(ctx: Ctx<'js>, proxy: JsValue<'js>) -> JsValue<'js> {
    // SAFETY: the context and the value are alive. The result is an owned reference.
    let target = unsafe {
        let target = qjs::JS_GetProxyTarget(ctx.as_raw().as_ptr(), proxy.as_raw());
        JsValue::from_raw(ctx.clone(), target)
    };
    if target.is_exception() {
        ctx.catch();
        return JsValue::new_null(ctx);
    }
    target
}

/// State and result. Unlike `Promise::result` this does not mark a rejection as handled.
fn promise<'js>(ctx: Ctx<'js>, promise: Promise<'js>) -> List<(&'static str, JsValue<'js>)> {
    let state = match promise.state() {
        PromiseState::Pending => "pending",
        PromiseState::Resolved => "fulfilled",
        PromiseState::Rejected => "rejected",
    };
    // SAFETY: the context and the value are alive. The result is an owned reference.
    let result = unsafe {
        let result = qjs::JS_PromiseResult(ctx.as_raw().as_ptr(), promise.as_raw());
        JsValue::from_raw(ctx, result)
    };
    List((state, result))
}
