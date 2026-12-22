use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use rust_runjs::compile::Language;
use rust_runjs::output::{
    Atom, Body, Entry, Frame, Key, Level, Object, Property, Shape, Span, SpanKind, Value,
};
use rust_runjs::run::{Event, Options, Outcome, Run};

fn options() -> Options {
    Options {
        language: Language::JavaScript,
        auto_log: true,
        show_undefined: false,
        time_limit: Duration::from_secs(10),
    }
}

fn events(source: &str, options: Options) -> Vec<Event> {
    let run = Run::start(source.into(), options, || {});
    std::iter::from_fn(|| run.next()).collect()
}

/// Every entry of a whole run, and how it ended.
#[track_caller]
fn run(source: &str, options: Options) -> (Vec<Entry>, Outcome) {
    let mut events = events(source, options);
    let Some(Event::Finished { outcome, .. }) = events.pop() else {
        panic!("the last event is not Finished: {source}");
    };
    let entries = events.into_iter().map(|event| match event {
        Event::Entry(entry) => entry,
        event => panic!("unexpected {event:?}: {source}"),
    });
    (entries.collect(), outcome)
}

/// `line level text`, with `-` for an unknown line. Leaves out the stack.
fn describe(entry: &Entry) -> String {
    let line = entry.line.map_or("-".into(), |line| line.to_string());
    let level = match entry.level {
        Level::Result => "=",
        Level::Log => "log",
        Level::Info => "info",
        Level::Warn => "warn",
        Level::Error => "error",
    };
    let text = entry.to_string();
    let text = text.split("\n    at ").next().unwrap();
    format!("{line} {level} {text}")
}

#[track_caller]
fn check_with(options: Options, source: &str, expected: &[&str]) {
    let (entries, outcome) = run(source, options);
    let entries: Vec<_> = entries.iter().map(describe).collect();
    assert_eq!(entries, expected, "{source}");
    assert_eq!(outcome, Outcome::Completed, "{source}");
}

#[track_caller]
fn check(source: &str, expected: &[&str]) {
    check_with(options(), source, expected);
}

#[track_caller]
fn check_typescript(source: &str, expected: &[&str]) {
    let language = Language::TypeScript;
    check_with(
        Options {
            language,
            ..options()
        },
        source,
        expected,
    );
}

/// Checks how the value of an expression is shown.
#[track_caller]
fn shows(expression: &str, expected: &str) {
    let (entries, _) = run(&format!("({expression})"), options());
    let entries: Vec<_> = entries.iter().map(describe).collect();
    assert_eq!(entries, [format!("1 = {expected}")], "{expression}");
}

#[track_caller]
fn only_value(source: &str) -> Value {
    let (mut entries, _) = run(source, options());
    match entries.pop().map(|entry| entry.body) {
        Some(Body::Values(mut values)) if entries.is_empty() && values.len() == 1 => {
            values.remove(0)
        }
        body => panic!("expected one value, got {entries:?} {body:?}"),
    }
}

mod top_level_results {
    use super::*;

    #[test]
    fn each_expression_is_reported_at_its_line() {
        check(
            "1 + 1\nlet x = 2\nx * 5; x = 7\nif (x) x;\n\n[x,\n x]",
            &["1 = 2", "3 = 10", "3 = 7", "6 = [7, 7]"],
        );
    }

    #[test]
    fn comments_stay_outside() {
        check(
            "let a = 1\n\
             a // note\n\
             a /* after */\n\
             /* before */ a;\n\
             (a /* inside */) // end\n\
             a /* two\n\
             lines */ + 1",
            &["2 = 1", "3 = 1", "4 = 1", "5 = 1", "6 = 2"],
        );
    }

    #[test]
    fn missing_semicolons_do_not_join_statements() {
        check(
            "let i = 1\ni++\n(i)\nlet j = i\n++i",
            &["2 = 1", "3 = 2", "5 = 3"],
        );
    }

    #[test]
    fn undefined_is_reported_only_on_request() {
        let source = "undefined\nfunction f() {}\nf()\n1";
        check(source, &["4 = 1"]);
        let show_undefined = Options {
            show_undefined: true,
            ..options()
        };
        check_with(
            show_undefined,
            source,
            &["1 = undefined", "3 = undefined", "4 = 1"],
        );
    }

    #[test]
    fn console_calls_are_not_reported_twice() {
        let show_undefined = Options {
            show_undefined: true,
            ..options()
        };
        check_with(
            show_undefined,
            "console.log(1);\n(console.info(2));\n[3].forEach(console.log)",
            &["1 log 1", "2 info 2", "3 log 3 0 [3]", "3 = undefined"],
        );
    }

    #[test]
    fn without_auto_log_only_the_console_reports() {
        let quiet = Options {
            auto_log: false,
            ..options()
        };
        check_with(quiet, "1\n'text'\nconsole.log(2)", &["3 log 2"]);
    }

    #[test]
    fn a_leading_string_is_a_value_and_not_a_directive() {
        check("'hello'\n\"it's\"", &["1 = hello", "2 = it's"]);
    }

    #[test]
    fn use_strict_works_and_is_not_reported() {
        check("x = 5", &["1 = 5"]);
        let error = "error Uncaught ReferenceError: x is not defined";
        check("'use strict'\nx = 5", &[&format!("2 {error}")]);
        check(
            "'first'\n'use strict'\nx = 5",
            &["1 = first", &format!("3 {error}")],
        );
    }

    #[test]
    fn sloppy_code_and_top_level_await_both_run() {
        check("await Promise.resolve(3)", &["1 = 3"]);
        check("with ({ a: 1 }) console.log(a)\n010", &["1 log 1", "2 = 8"]);
        check(
            "for await (const x of [1, 2]) console.log(x)",
            &["1 log 1", "1 log 2"],
        );
    }

    #[test]
    fn internals_do_not_show_up_on_the_global_object() {
        check("Object.keys(globalThis).includes('mine')", &["1 = false"]);
        check(
            "var mine = 1\nObject.keys(globalThis).filter((key) => key !== 'performance')",
            &["2 = [\"mine\"]"],
        );
    }
}

mod lines {
    use super::*;

    #[test]
    fn console_calls_know_their_line() {
        check(
            "function f(x) {\n  console.log(x)\n}\nf('a')\nsetTimeout(() => {\n  f('b')\n})\n\
             async function g() {\n  await null\n  console.log('c')\n}\ng(), 0",
            &["2 log a", "5 = 1", "12 = 0", "10 log c", "2 log b"],
        );
    }

    #[test]
    fn a_console_method_used_as_callback_reports_the_line_that_passed_it() {
        check(
            "[1]\n  .map((x) => x)\n  .forEach(console.log)\n\
             const { log } = console\n\
             const timer = setTimeout(log, 1, 'timer', 'extra')\n\
             const promise = Promise.resolve('resolved')\n  .then(log)\n\
             const other = Promise.reject('rejected')\n  .catch(console.warn)",
            &[
                "3 log 1 0 [1]",
                "7 log resolved",
                "9 warn rejected",
                "5 log timer extra",
            ],
        );
    }

    #[test]
    fn code_made_from_strings_reports_the_line_that_ran_it() {
        check(
            "\neval('\\n\\nconsole.log(1)')\nnew Function('null.x')()",
            &[
                "2 log 1",
                "3 error Uncaught TypeError: cannot read property 'x' of null",
            ],
        );
    }

    #[test]
    fn typescript_lines_survive_removing_types() {
        check_typescript(
            "interface Point {\n  x: number\n}\n\
             const p: Point = { x: 1 }\n\
             p\n\
             type Id = string\n\
             [1, 2]\n  .map((n: number) => n * 2)\n  .forEach((n) =>\n    console.log('é', n))\n\
             function fail(message: string): never {\n  throw new Error(message)\n}\n\
             fail('no' as string)",
            &[
                "5 = {x: 1}",
                "10 log é 2",
                "10 log é 4",
                "12 error Uncaught Error: no",
            ],
        );
    }

    #[test]
    fn an_error_has_the_stack_of_user_code() {
        let Value::Error(error) = only_value(
            "const make = () => new Error('x')\nfunction outer() {\n  return [0].map(make)[0]\n}\n\
             console.log(\n  outer())",
        ) else {
            panic!("not an error");
        };
        let frame = |function: &str, line| Frame {
            function: function.into(),
            line,
        };
        assert_eq!(
            error.stack,
            [frame("make", 1), frame("outer", 3), frame("<script>", 6)]
        );
    }
}

mod typescript {
    use super::*;

    #[test]
    fn enums_namespaces_and_parameter_properties_work() {
        check_typescript(
            "enum Color { Red, Green = 'g' }\n\
             Color\n\
             class Pet { constructor(public name: string, private age = 3) {} }\n\
             new Pet('Rex')\n\
             namespace N { export const v = 9 }\n\
             N.v\n\
             const enum K { One = 1 }\n\
             K.One",
            &[
                "2 = {\"0\": \"Red\", Red: 0, Green: \"g\"}",
                "4 = Pet {name: \"Rex\", age: 3}",
                "6 = 9",
                "8 = 1",
            ],
        );
    }

    #[test]
    fn type_syntax_is_accepted_around_expressions() {
        check_typescript(
            "let u!: string\n\
             <any>7\n\
             8 satisfies number\n\
             function id<T>(x: T): T { return x }\n\
             id<number>(9) as unknown\n\
             await Promise.resolve(10 as const)\n\
             x = 11",
            &["2 = 7", "3 = 8", "5 = 9", "6 = 10", "7 = 11"],
        );
    }

    #[test]
    fn type_syntax_is_an_error_in_javascript() {
        let (entries, _) = run("1\nlet x: number = 1", options());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].line, Some(2));
        assert!(entries[0].to_string().starts_with("Uncaught SyntaxError: "));
    }
}

mod errors {
    use super::*;

    #[test]
    fn syntax_errors_have_a_line_and_nothing_runs() {
        for language in [Language::JavaScript, Language::TypeScript] {
            let options = Options {
                language,
                ..options()
            };
            let (entries, outcome) = run("console.log(1)\nlet y = ;", options);
            assert_eq!(
                entries.iter().map(describe).collect::<Vec<_>>(),
                ["2 error Uncaught SyntaxError: Unexpected token"]
            );
            assert_eq!(outcome, Outcome::Completed);
        }
    }

    #[test]
    fn errors_only_the_engine_finds_have_a_line() {
        let source = "let a = 1\n\nlet a = 2";
        let expected =
            &["3 error Uncaught SyntaxError: invalid redefinition of lexical identifier"];
        check(source, expected);
        check_typescript(source, expected);
    }

    #[test]
    fn import_and_export_are_refused() {
        let refusal = "error Uncaught SyntaxError: import and export do not work here, \
                       the playground has no module loader";
        check(
            "console.log(1)\nimport x from 'x'\nexport const y = 1",
            &[&format!("2 {refusal}"), &format!("3 {refusal}")],
        );
        check_typescript("import type { X } from 'x'", &[&format!("1 {refusal}")]);
    }

    #[test]
    fn an_uncaught_error_ends_the_script_but_not_its_callbacks() {
        check(
            "queueMicrotask(() => console.log('microtask'))\n\
             const timer = setTimeout(() => console.log('timer'))\n\
             function f() {\n  null.x\n}\n\
             f()\n\
             console.log('never')",
            &[
                "4 error Uncaught TypeError: cannot read property 'x' of null",
                "1 log microtask",
                "2 log timer",
            ],
        );
        check(
            "try { null.x } catch (e) { console.log(e.name) }",
            &["1 log TypeError"],
        );
    }

    #[test]
    fn a_throwing_timer_does_not_stop_the_others() {
        check(
            "const first = setTimeout(() => {\n  throw new Error('one')\n}, 1)\n\
             const second = setTimeout(() => console.log('two'), 2)",
            &["2 error Uncaught Error: one", "4 log two"],
        );
    }

    #[test]
    fn a_throwing_microtask_is_reported() {
        check(
            "queueMicrotask(() => { throw new Error('one') })\n\
             queueMicrotask(() => console.log('two'))",
            &["1 error Uncaught Error: one", "2 log two"],
        );
    }

    #[test]
    fn unhandled_rejections_are_reported_and_handled_ones_are_not() {
        check(
            "let p = Promise.reject(new Error('lost'))",
            &["1 error Uncaught Error: lost"],
        );
        check(
            "let p = Promise.reject(new Error('kept'))\np.catch(() => {}), 0",
            &["2 = 0"],
        );
        // Handled later, but in the same turn.
        check(
            "let p = Promise.reject(new Error('kept'))\n\
             queueMicrotask(() => p.catch((e) => console.log(e.message)))",
            &["2 log kept"],
        );
        // Looking at a rejected promise does not handle it.
        check(
            "let p = Promise.reject(new Error('lost'))\nconsole.log(p)",
            &[
                "2 log Promise {<rejected>, [Error: lost]}",
                "1 error Uncaught Error: lost",
            ],
        );
        check(
            "async function f() {\n  await null\n  throw new Error('late')\n}\nf(), 0",
            &["5 = 0", "3 error Uncaught Error: late"],
        );
    }

    #[test]
    fn thrown_values_without_a_stack_have_a_line() {
        check("\nthrow 'text'", &["2 error Uncaught text"]);
        check(
            "const f = () => {\n  throw { code: 1 }\n}\nf()",
            &["2 error Uncaught {code: 1}"],
        );
        check(
            "async function f() {\n  await null\n  throw null\n}\nf(), 0",
            &["5 = 0", "3 error Uncaught null"],
        );
        check(
            "\nlet p = Promise.reject(undefined)",
            &["2 error Uncaught undefined"],
        );
        check("\nawait Promise.reject(5)", &["2 error Uncaught 5"]);
    }

    #[test]
    fn infinite_recursion_can_be_caught() {
        check(
            "function f() { return f() + 1 }\n\
             try { f() } catch (e) { console.log(e instanceof RangeError) }\n\
             f()",
            &[
                "2 log true",
                "1 error Uncaught RangeError: Maximum call stack size exceeded",
            ],
        );
    }

    #[test]
    fn running_out_of_memory_is_reported() {
        let out_of_memory = "error Uncaught InternalError: out of memory";
        let grow = "while (true) hoard.push(new ArrayBuffer(20_000_000))";
        check(
            &format!("const hoard = []\n{grow}"),
            &[&format!("2 {out_of_memory}")],
        );
        // The memory of a failed callback is free again for the next one.
        check(
            &format!(
                "const first = setTimeout(() => {{\nconst hoard = []\n{grow}\n}})\n\
                 const second = setTimeout(() => console.log('next'), 1)"
            ),
            &[&format!("3 {out_of_memory}"), "5 log next"],
        );
        // Small objects leave no room even for the error.
        check(
            "const hoard = []\nfor (;;) hoard.push({})",
            &[&format!("- {out_of_memory}")],
        );
    }
}

mod outcomes {
    use super::*;

    fn outcome(source: &str) -> Outcome {
        let time_limit = Duration::from_millis(100);
        let (_, outcome) = run(
            source,
            Options {
                time_limit,
                ..options()
            },
        );
        outcome
    }

    #[test]
    fn a_stuck_script_times_out() {
        for source in [
            "while (true) {}",
            "while (true) try { while (true) {} } catch {} finally { continue }",
            "/(a+)+$/.test('a'.repeat(40) + 'b')",
            "(function f() { Promise.resolve().then(f) })()",
            "(function f() { Promise.reject().then(f, f); Promise.reject().then(f, f) })()",
            "setTimeout(() => { while (true) {} })",
            "console.log({ a: 1 }); for (;;);",
        ] {
            assert_eq!(outcome(source), Outcome::TimedOut, "{source}");
        }
    }

    #[test]
    fn a_stopped_script_does_not_wait_for_its_timers() {
        let started = Instant::now();
        let timer = "setTimeout(() => {}, 30_000);";
        assert_eq!(outcome(&format!("{timer} for (;;);")), Outcome::TimedOut);
        let (_, outcome) = run(&format!("{timer} for (;;) console.log()"), options());
        assert_eq!(outcome, Outcome::TooMuchOutput);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_time_limit_is_for_one_turn_and_not_for_the_whole_run() {
        let source = "let n = 0\nconst id = setInterval(() => {\n\
                      if (++n === 10) clearInterval(id)\n}, 80)";
        let time_limit = Duration::from_millis(500);
        let started = Instant::now();
        let options = Options {
            time_limit,
            auto_log: false,
            ..options()
        };
        check_with(options, source, &[]);
        assert!(started.elapsed() > time_limit);
    }

    #[test]
    fn a_promise_that_never_settles_does_not_keep_the_run_alive() {
        check("await new Promise(() => {})", &[]);
    }

    #[test]
    fn output_stops_at_ten_thousand_entries() {
        let print = |count| {
            let source = format!("for (let i = 0; i < {count}; i++) console.log(i)");
            let (entries, outcome) = run(&source, options());
            (entries.len(), outcome)
        };
        assert_eq!(print("10_000"), (10_000, Outcome::Completed));
        assert_eq!(print("Infinity"), (10_000, Outcome::TooMuchOutput));
    }

    #[test]
    fn output_stops_when_it_takes_too_much_memory() {
        let source = "const big = Array(99).fill('x'.repeat(10_000)); for (;;) console.log(big)";
        let (entries, outcome) = run(source, options());
        assert!((10..100).contains(&entries.len()), "{}", entries.len());
        assert_eq!(outcome, Outcome::TooMuchOutput);
    }
}

mod cancellation {
    use super::*;

    /// Drops the run after its first entry and waits for the script's thread to end.
    #[track_caller]
    fn stops_when_dropped(source: &str) {
        let (alive, ended) = mpsc::channel::<()>();
        let time_limit = Duration::from_secs(60);
        let run = Run::start(
            source.into(),
            Options {
                time_limit,
                ..options()
            },
            move || {
                let _ = &alive;
            },
        );
        assert!(matches!(run.next(), Some(Event::Entry(_))));
        assert_eq!(ended.try_recv(), Err(mpsc::TryRecvError::Empty));
        drop(run);
        let ended = ended.recv_timeout(Duration::from_secs(5));
        assert_eq!(ended, Err(RecvTimeoutError::Disconnected), "{source}");
    }

    #[test]
    fn dropping_the_run_stops_a_busy_script() {
        stops_when_dropped("console.log(1); while (true) {}");
    }

    #[test]
    fn dropping_the_run_wakes_a_sleeping_timer() {
        stops_when_dropped("console.log(1); setTimeout(() => {}, 1_000_000)");
    }

    #[test]
    fn dropping_the_run_ends_an_interval() {
        stops_when_dropped("setInterval(() => console.log(1), 1)");
    }
}

#[test]
fn the_ui_is_woken_for_every_event() {
    let woken = Arc::new(AtomicUsize::new(0));
    let run = Run::start("1; 2; console.clear()".into(), options(), {
        let woken = woken.clone();
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        }
    });
    let mut events = 0;
    let deadline = Instant::now() + Duration::from_secs(5);
    while woken.load(Ordering::SeqCst) < 4 && Instant::now() < deadline {
        events += run.poll().count();
    }
    events += run.poll().count();
    assert_eq!((events, woken.load(Ordering::SeqCst)), (4, 4));
}

mod timers {
    use super::*;

    #[test]
    fn timers_run_by_due_time_and_then_by_creation() {
        check(
            "const log = (x) => () => console.log(x)\n\
             void [\n\
             setTimeout(log('late'), 200),\n\
             setTimeout(log('first'), 20),\n\
             setTimeout(log('second'), 20),\n\
             setImmediate(log('immediate')),\n\
             setTimeout(log('zero')),\n\
             queueMicrotask(log('microtask')),\n\
             ]\n\
             console.log('sync')",
            &[
                "10 log sync",
                "1 log microtask",
                "1 log immediate",
                "1 log zero",
                "1 log first",
                "1 log second",
                "1 log late",
            ],
        );
    }

    #[test]
    fn timers_pass_arguments_and_nest() {
        check(
            "let id = setTimeout((a, b) => {\n\
             console.log(a, b)\n\
             setTimeout((c) => console.log(c), 1, a + b)\n\
             }, 1, 2, 3)",
            &["2 log 2 3", "3 log 5"],
        );
    }

    #[test]
    fn microtasks_run_before_the_next_timer() {
        check(
            "const first = setTimeout(() => {\n\
             queueMicrotask(() => console.log('microtask'))\n\
             })\n\
             const second = setTimeout(() => console.log('timer'))",
            &["2 log microtask", "4 log timer"],
        );
    }

    #[test]
    fn cleared_timers_do_not_run() {
        check(
            "let id = setTimeout(() => console.log('cleared'))\n\
             let kept = setTimeout(() => console.log('kept'))\n\
             clearTimeout(id)\n\
             clearTimeout(undefined)\n\
             clearTimeout(12345)",
            &["2 log kept"],
        );
        check(
            "let n = 0\n\
             const id = setInterval((step) => {\n\
             console.log(n += step)\n\
             if (n === 6) clearInterval(id)\n\
             }, 1, 2)",
            &["3 log 2", "3 log 4", "3 log 6"],
        );
    }

    #[test]
    fn a_timer_needs_a_function() {
        check(
            "try { setTimeout('code') } catch (e) { console.log(e instanceof TypeError) }",
            &["1 log true"],
        );
    }

    #[test]
    fn awaiting_a_timer_takes_that_long() {
        check(
            "const start = performance.now()\n\
             await new Promise((resolve) => setTimeout(resolve, 30)), 0\n\
             performance.now() - start >= 30",
            &["2 = 0", "3 = true"],
        );
    }
}

mod values {
    use super::*;

    #[test]
    fn primitives() {
        shows("'a\\n\"b\"'", "a\n\"b\"");
        shows("['a\\n\"b\"']", r#"["a\n\"b\""]"#);
        shows(
            "[undefined, null, true, 1.5, -0, 0, NaN, 10n]",
            "[undefined, null, true, 1.5, -0, 0, NaN, 10n]",
        );
        shows(
            "[Symbol('id'), Symbol(), Symbol.iterator]",
            "[Symbol(id), Symbol(), Symbol(Symbol.iterator)]",
        );
        shows(
            "[Object(1), Object('s'), Object(false), Object(2n), Object(Symbol('x'))]",
            r#"[[Number: 1], [String: "s"], [Boolean: false], [BigInt: 2n], [Symbol: Symbol(x)]]"#,
        );
    }

    #[test]
    fn objects_and_arrays() {
        shows("{}", "{}");
        shows("[]", "[]");
        shows(
            "{ a: 1, 'b c': [2], $d_1: {}, 3: 4, 'é': 5 }",
            r#"{"3": 4, a: 1, "b c": [2], $d_1: {}, é: 5}"#,
        );
        shows(
            "{ [Symbol('key')]: 1, '[Symbol(key)]': 2 }",
            r#"{"[Symbol(key)]": 2, [Symbol(key)]: 1}"#,
        );
        shows("[1, , 3, , ,]", "[1, <1 empty item>, 3, <2 empty items>]");
        shows("Object.assign([1], { extra: 2 })", "[1, extra: 2]");
        shows(
            "(function () { return arguments })(1, 'a')",
            r#"Arguments [1, "a"]"#,
        );
        shows("Object.defineProperty({}, 'hidden', { value: 1 })", "{}");
    }

    #[test]
    fn instances_show_their_class() {
        shows("new (class Point { x = 1; #secret = 2 })", "Point {x: 1}");
        shows("new (class {})", "{}");
        shows(
            "new (class Stack extends Array {})(1, 2)",
            "Stack(2) [1, 2]",
        );
        shows("new (class Cache extends Map {})", "Cache(0) {}");
        shows("Object.create({ inherited: 1 })", "{}");
        shows("Object.create(null)", "[Object: null prototype] {}");
        shows("[Math, [].values()]", "[Math {}, Array Iterator {}]");
    }

    #[test]
    fn collections() {
        shows(
            "new Map([['a', { x: 1 }], [{ k: 1 }, 'v']])",
            r#"Map(2) {"a" => {x: 1}, {k: 1} => "v"}"#,
        );
        shows("new Set([1, 'a', [2]])", r#"Set(3) {1, "a", [2]}"#);
        shows("[new WeakMap(), new WeakSet()]", "[WeakMap {}, WeakSet {}]");
    }

    #[test]
    fn functions_and_classes() {
        shows(
            "[() => {}, function f() {}, class A {}, class B extends Map {}, class {}]",
            "[[Function (anonymous)], [Function: f], [class A], [class B extends Map], \
             [class (anonymous)]]",
        );
        shows(
            "[async () => {}, function* g() {}, async function* h() {}, Math.max]",
            "[[AsyncFunction (anonymous)], [GeneratorFunction: g], \
             [AsyncGeneratorFunction: h], [Function: max]]",
        );
        shows("class A { static x = 1 }", "[class A] {x: 1}");
    }

    #[test]
    fn built_in_objects() {
        shows(
            "[new Date(0), new Date(NaN), /a\\/b/gi]",
            r"[1970-01-01T00:00:00.000Z, Invalid Date, /a\/b/gi]",
        );
        shows(
            "[new Uint8Array([1, 2]), new Float64Array(1), new BigInt64Array(1)]",
            "[Uint8Array(2) [1, 2], Float64Array(1) [0], BigInt64Array(1) [0n]]",
        );
        shows(
            "[new ArrayBuffer(2), new DataView(new Uint8Array([1, 2, 3]).buffer, 1)]",
            "[ArrayBuffer(2) [0, 0], DataView(2) [2, 3]]",
        );
        shows(
            "[Promise.resolve({ a: 1 }), new Promise(() => {})]",
            "[Promise {{a: 1}}, Promise {<pending>}]",
        );
    }

    #[test]
    fn errors() {
        shows("new TypeError('bad')", "TypeError: bad");
        shows(
            "[new RangeError('bad'), new Error()]",
            "[[RangeError: bad], [Error]]",
        );
        shows(
            "new (class MyError extends Error {})('mine')",
            "MyError: mine",
        );
        shows(
            "Object.assign(new Error('a', { cause: new Error('b') }), { code: 'E1' })",
            r#"Error: a {code: "E1", cause: [Error: b]}"#,
        );
        shows(
            "new AggregateError([new Error('1'), 2], 'many')",
            "AggregateError: many {errors: [[Error: 1], 2]}",
        );
        shows("new DOMException('stop', 'AbortError')", "AbortError: stop");
    }

    #[test]
    fn circular_references() {
        shows(
            "(() => { const a = { list: [] }; a.self = a; a.list.push(a); return a })()",
            "{list: [[Circular]], self: [Circular]}",
        );
        shows(
            "(() => { const twice = {}; return [twice, twice] })()",
            "[{}, {}]",
        );
    }

    #[test]
    fn getters_are_named_and_never_run() {
        check(
            "let ran = 0\n\
             const o = { get a() { ran++ }, set b(v) {}, get c() { ran++ }, set c(v) {} }\n\
             console.log(o, [o])\n\
             ran",
            &[
                "3 log {a: [Getter], b: [Setter], c: [Getter/Setter]} \
                 [{a: [Getter], b: [Setter], c: [Getter/Setter]}]",
                "4 = 0",
            ],
        );
    }

    #[test]
    fn proxies_show_their_target_and_their_traps_never_run() {
        check(
            "let ran = 0\n\
             const traps = new Proxy({}, { get: () => () => ran++ })\n\
             const proxy = (target) => new Proxy(target, traps)\n\
             console.log(proxy({ a: 1 }), proxy([1]), proxy(() => {}), proxy(new Map))\n\
             console.log(Object.create(proxy({})))\n\
             console.table(proxy([proxy({ a: 1 })]))\n\
             ran",
            &[
                "4 log Proxy {a: 1} Proxy [1] Proxy([Function (anonymous)]) Proxy(Map(0)) {}",
                "5 log [Object: null prototype] {}",
                "6 log (index)\ta\n0\t1",
                "7 = 0",
            ],
        );
        shows(
            "(() => { const { proxy, revoke } = Proxy.revocable({}, {}); revoke(); return [proxy] })()",
            "[[Revoked Proxy]]",
        );
    }

    #[test]
    fn hostile_values_do_not_break_the_console() {
        shows(
            "{ toString() { throw 1 }, [Symbol.toPrimitive]() { throw 2 } }",
            "{toString: [Function: toString], \
             [Symbol(Symbol.toPrimitive)]: [Function: [Symbol.toPrimitive]]}",
        );
        shows(
            "new (class { static get name() { throw 1 } get [Symbol.toStringTag]() { throw 2 } })",
            "{}",
        );
        shows(
            "Object.defineProperties(new Error('m'), { name: { get() { throw 1 } }, \
             message: { get() { throw 2 } }, stack: { get() { throw 3 } } })",
            "Error",
        );
        shows(
            "Object.defineProperty(/a/g, 'flags', { get() { throw 1 } })",
            "/a/g",
        );
        shows(
            "(() => { const b = new ArrayBuffer(4), v = new DataView(b); b.transfer(); return [b, v] })()",
            "[ArrayBuffer(0) [], DataView(0) []]",
        );
        shows("'\\ud800' + 'x'", "\u{fffd}x");
    }

    #[test]
    fn frames_a_script_made_up_are_left_out() {
        let source = "const frames = ['0:0', '1:0', '2:9999', '99:1', '99999999999:1', '1:1']\n\
                      const stack = frames.map((at) => `    at f (script.js:${at})`).join('\\n')\n\
                      Error.prepareStackTrace = () => stack\n\
                      console.log(new Error('m'))";
        let lines = |language| {
            let (entries, _) = run(
                source,
                Options {
                    language,
                    auto_log: false,
                    ..options()
                },
            );
            let Body::Values(values) = &entries[0].body else {
                panic!("not a value: {entries:?}");
            };
            let [Value::Error(error)] = values.as_slice() else {
                panic!("not an error: {values:?}");
            };
            error.stack.iter().map(|f| f.line).collect::<Vec<_>>()
        };
        assert_eq!(lines(Language::TypeScript), [1]);
        // Without a source map only the line matters.
        assert_eq!(lines(Language::JavaScript), [1, 2, 1]);
    }

    #[test]
    fn a_script_that_breaks_the_built_ins_still_gets_output() {
        let quiet = Options {
            auto_log: false,
            ..options()
        };
        check_with(
            quiet,
            "const map = new Map([[1, 2]]), set = new Set([3]), { ownKeys } = Reflect\n\
             const types = [Array, Map, Set, Object, Promise, RegExp, String, Error]\n\
             for (let i = 0; i < types.length; i++) {\n\
             const { prototype } = types[i], names = ownKeys(prototype)\n\
             for (let j = 0; j < names.length; j++)\n\
             if (names[j] !== 'constructor') try { prototype[names[j]] = null } catch {}\n\
             }\n\
             JSON.stringify = Object.keys = Reflect.ownKeys = null\n\
             Object.prototype.toJSON = () => 'broken'\n\
             Error.stackTraceLimit = 0\n\
             Error.prepareStackTrace = () => 5\n\
             setTimeout(() => console.log('timer'))\n\
             console.log('%s', [1, { a: map }], set)\n\
             console.log(structuredClone({ a: [1] }))\n\
             throw 'done'",
            &[
                "13 log [1, {a: Map(1) {1 => 2}}] Set(1) {3}",
                "14 log {a: [1]}",
                "15 error Uncaught done",
                "12 log timer",
            ],
        );
    }

    #[test]
    fn big_values_are_cut() {
        let Value::Object(numbers) = only_value("Array.from({ length: 150 }, (_, i) => i)") else {
            panic!("not an object");
        };
        assert_eq!((numbers.properties.len(), numbers.omitted), (100, 50));

        let Value::String(text) = only_value("'x'.repeat(10_003)") else {
            panic!("not a string");
        };
        assert_eq!(text, format!("{}… 3 more characters", "x".repeat(10_000)));

        shows(
            "(() => { let o = 'end'; for (let i = 0; i < 9; i++) o = { o }; return o })()",
            "{o: {o: {o: {o: {o: {o: [Object]}}}}}}",
        );

        let wide = "Array(100).fill(Array(100).fill(Array(100).fill(0)))";
        assert!(only_value(wide).to_string().len() < 100_000);
    }

    #[test]
    fn a_huge_sparse_array_is_quick_to_show() {
        let text = only_value("new Array(4_000_000_000)").to_string();
        assert!(text.starts_with("[<") && text.ends_with(" more]"), "{text}");
    }

    #[test]
    fn spans_tell_apart_the_parts_of_a_value() {
        let value = only_value("console.log({ a: 'x', b: [1n, null] })");
        let spans = value.spans();
        let find = |text: &str| {
            spans
                .iter()
                .find(|span| span.text == text)
                .map(|span| span.kind)
        };
        assert_eq!(find("a"), Some(SpanKind::Key));
        assert_eq!(find("\"x\""), Some(SpanKind::String));
        assert_eq!(find("1n"), Some(SpanKind::Atom(Atom::Number)));
        assert_eq!(find("null"), Some(SpanKind::Atom(Atom::Nullish)));
        assert_eq!(find("{"), Some(SpanKind::Punctuation));
        let joined: String = spans.into_iter().map(|Span { text, .. }| text).collect();
        assert_eq!(joined, value.to_string());
    }

    #[test]
    fn values_arrive_as_data() {
        assert_eq!(
            only_value("new Map([['k', 1]])"),
            Value::Object(Object {
                label: Some("Map(1)".into()),
                shape: Shape::Record,
                properties: vec![Property {
                    key: Key::Value(Box::new(Value::String("k".into()))),
                    value: Value::Atom(Atom::Number, "1".into()),
                }],
                omitted: 0,
            })
        );
    }
}

mod console {
    use super::*;

    #[test]
    fn levels() {
        check(
            "console.log(1); console.debug(2); console.dir(3, {})\n\
             console.info(4); console.warn(5); console.error(6)\n\
             console.log()",
            &[
                "1 log 1",
                "1 log 2",
                "1 log 3",
                "2 info 4",
                "2 warn 5",
                "2 error 6",
                "3 log ",
            ],
        );
    }

    #[test]
    fn format_specifiers() {
        check(
            "console.log('%s is %d, %i or %f', 'Al', '42', '42.9', '1.5', 'rest', { a: 1 })\n\
             console.log('%o %O %j %c100%%', { a: ['x'] }, [1], { b: 2 }, 'color: red')\n\
             console.log('%s %s %x', 'one')\n\
             console.log('100%% %s')\n\
             console.log('%d %d %s', { valueOf() { throw 1 } }, 5n, Symbol('s'))\n\
             console.log({ a: 1 }, '%s', 'b')",
            &[
                "1 log Al is 42, 42 or 1.5 rest {a: 1}",
                "2 log {a: [\"x\"]} [1] {\"b\":2} 100%",
                "3 log one %s %x",
                "4 log 100%% %s",
                "5 log NaN 5n Symbol(s)",
                "6 log {a: 1} %s b",
            ],
        );
    }

    #[test]
    fn groups_indent_what_follows() {
        let source = "console.group('outer')\n1\nconsole.groupCollapsed('inner')\n\
                      console.log(2)\nconsole.groupEnd()\nconsole.group()\nconsole.log(3)\n\
                      console.groupEnd()\nconsole.groupEnd()\nconsole.groupEnd()\nconsole.log(4)";
        let (entries, _) = run(source, options());
        let shown: Vec<_> = entries
            .iter()
            .map(|entry| (entry.depth, entry.to_string()))
            .collect();
        let expected = [
            (0, "outer"),
            (1, "1"),
            (1, "inner"),
            (2, "2"),
            (2, "3"),
            (0, "4"),
        ];
        assert_eq!(shown, expected.map(|(depth, text)| (depth, text.into())));
    }

    #[test]
    fn counters() {
        check(
            "console.count(); console.count(); console.count('x')\n\
             console.countReset(); console.count()\n\
             console.countReset('missing')",
            &[
                "1 log default: 1",
                "1 log default: 2",
                "1 log x: 1",
                "2 log default: 1",
                "3 warn Counter \"missing\" does not exist",
            ],
        );
    }

    #[test]
    fn stopwatches() {
        let source = "console.time('t'); console.time('t')\nconsole.timeLog('t', 5)\n\
                      console.timeEnd('t')\nconsole.timeEnd('t')";
        let (entries, _) = run(source, options());
        let texts: Vec<_> = entries.iter().map(Entry::to_string).collect();
        assert_eq!(texts.len(), 4);
        assert_eq!(texts[0], "Timer \"t\" already exists");
        assert!(texts[1].starts_with("t: ") && texts[1].ends_with("ms 5"));
        assert!(texts[2].starts_with("t: ") && texts[2].ends_with("ms"));
        assert_eq!(texts[3], "Timer \"t\" does not exist");
    }

    #[test]
    fn assertions_report_only_failures() {
        check(
            "console.assert(true, 'fine')\n\
             console.assert(false)\n\
             console.assert(0, '%s is wrong', 'x', 1)\n\
             console.assert('', { a: 1 })",
            &[
                "2 error Assertion failed",
                "3 error Assertion failed: x is wrong 1",
                "4 error Assertion failed {a: 1}",
            ],
        );
    }

    #[test]
    fn trace_shows_the_stack() {
        let (entries, _) = run(
            "function f() {\n  console.trace('here', 1)\n}\nf()",
            options(),
        );
        assert_eq!(
            entries[0].to_string(),
            "Trace: here 1\n    at f (line 2)\n    at <script> (line 4)"
        );
    }

    #[test]
    fn clear_is_an_event_and_leaves_the_group() {
        let events = events(
            "console.group('g'); console.clear(); console.log(1)",
            options(),
        );
        assert_eq!(events.len(), 4);
        assert_eq!(events[1], Event::Clear);
        assert!(matches!(&events[2], Event::Entry(entry) if entry.depth == 0));
    }

    #[test]
    fn tables() {
        check(
            "console.table([{ a: 1, b: 'x' }, { a: 2, c: [3] }, 'text'])",
            &["1 log (index)\ta\tb\tc\tValue\n0\t1\tx\t\t\n1\t2\t\t[3]\t\n2\t\t\t\ttext"],
        );
        check(
            "console.table({ x: [1, 2], y: [3, 4] }, ['1'])",
            &["1 log (index)\t1\nx\t2\ny\t4"],
        );
        check(
            "console.table(new Map([['k', { v: 1 }]])); console.table(new Set(['s']))",
            &[
                "1 log (index)\tKey\tv\n0\tk\t1",
                "1 log (index)\tValue\n0\ts",
            ],
        );
        check("console.table(5)", &["1 log 5"]);
        let (entries, _) = run("console.table(Array(1_005).fill(0))", options());
        let Body::Table(table) = &entries[0].body else {
            panic!("not a table");
        };
        assert_eq!(table.rows.len(), 1_001);
        assert_eq!(
            table.rows[1_000],
            [Some(Value::Atom(Atom::Note, "… 5 more".into())), None]
        );
    }
}

mod structured_clone {
    use super::*;

    #[test]
    fn copies_are_deep_and_belong_to_the_script() {
        check(
            "const source = { list: [1, { d: new Date(0) }], map: new Map([[1, new Set([2])]]),\n\
             error: new TypeError('t'), bytes: new Uint8Array([1, 2]), re: /x/g }\n\
             source.self = source\n\
             const copy = structuredClone(source)\n\
             console.log(copy)\n\
             copy.self === copy && copy !== source && copy.list !== source.list\n\
             copy.list instanceof Array && copy.map instanceof Map && copy.error instanceof TypeError\n\
             Object.getPrototypeOf(copy) === Object.prototype",
            &[
                "3 = {list: [1, {d: 1970-01-01T00:00:00.000Z}], map: Map(1) {1 => Set(1) {2}}, \
                 error: [TypeError: t], bytes: Uint8Array(2) [1, 2], re: /x/g, self: [Circular]}",
                "5 log {list: [1, {d: 1970-01-01T00:00:00.000Z}], map: Map(1) {1 => Set(1) {2}}, \
                 error: [TypeError: t], bytes: Uint8Array(2) [1, 2], re: /x/g, self: [Circular]}",
                "6 = true",
                "7 = true",
                "8 = true",
            ],
        );
    }

    #[test]
    fn functions_and_symbols_cannot_be_cloned() {
        for value in ["() => {}", "{ a: Symbol('s') }", "new WeakMap()"] {
            check(
                &format!(
                    "try {{ structuredClone({value}) }}\n\
                     catch (e) {{ console.log(e.name, e instanceof DOMException) }}"
                ),
                &["2 log DataCloneError true"],
            );
        }
    }
}

mod fetching {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;
    use std::thread;

    use super::*;

    const SLOW: Duration = Duration::from_millis(500);

    /// Answers by path and remembers what it was asked.
    struct Server {
        url: String,
        /// Request line, headers and body of each request.
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let seen = requests.clone();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let seen = seen.clone();
                    thread::spawn(move || answer(stream.unwrap(), &seen));
                }
            });
            Self { url, requests }
        }

        fn requests(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }

        /// `check`, with `SERVER` replaced by the address of the server on both sides.
        #[track_caller]
        fn check(&self, source: &str, expected: &[&str]) {
            let expected: Vec<_> = expected
                .iter()
                .map(|text| text.replace("SERVER", &self.url))
                .collect();
            let expected: Vec<_> = expected.iter().map(String::as_str).collect();
            check(&source.replace("SERVER", &self.url), &expected);
        }
    }

    fn answer(stream: TcpStream, seen: &Mutex<Vec<String>>) {
        let mut reader = BufReader::new(stream);
        let mut request = String::new();
        while !request.ends_with("\r\n\r\n") {
            if reader.read_line(&mut request).unwrap_or(0) == 0 {
                return;
            }
        }
        let length = request
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .map_or(0, |length| length.parse().unwrap());
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        request += &String::from_utf8_lossy(&body);
        let path = request.split(' ').nth(1).unwrap().to_owned();
        seen.lock().unwrap().push(request);

        let (status, headers, body) = match path.as_str() {
            "/json" => (
                "200 OK",
                "content-type: application/json\r\nset-cookie: a=1\r\nset-cookie: b=2\r\n",
                "{\"id\":1}",
            ),
            "/slow" => {
                thread::sleep(SLOW);
                ("200 OK", "", "slow")
            }
            "/moved" => ("302 Found", "location: /json\r\n", ""),
            "/broken" => ("500 Internal Server Error", "", "\u{feff}h\u{e9}"),
            _ => ("404 Not Found", "", "nothing here"),
        };
        let length = body.len();
        let _ = write!(
            reader.get_mut(),
            "HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\nconnection: close\r\n\r\n{body}"
        );
    }

    #[test]
    fn a_response_has_a_status_headers_and_a_body() {
        Server::start().check(
            "const r = await fetch('SERVER/json');\n\
             [r.status, r.statusText, r.ok, r.url, r.redirected];\n\
             [r.headers.get('Content-Type'), r.headers.get('nope'), r.headers.getSetCookie()];\n\
             const data = await r.json();\n\
             data;\n\
             data instanceof Object",
            &[
                "2 = [200, \"OK\", true, \"SERVER/json\", false]",
                "3 = [\"application/json\", null, [\"a=1\", \"b=2\"]]",
                "5 = {id: 1}",
                "6 = true",
            ],
        );
    }

    #[test]
    fn an_error_status_is_still_a_response() {
        Server::start().check(
            "const r = await fetch('SERVER/broken');\n\
             [r.status, r.statusText, r.ok];\n\
             await r.text();\n\
             (await fetch('SERVER/nothing')).status;",
            &[
                "2 = [500, \"Internal Server Error\", false]",
                "3 = h\u{e9}",
                "4 = 404",
            ],
        );
    }

    #[test]
    fn requests_carry_the_method_headers_and_body() {
        let server = Server::start();
        server.check(
            "(await fetch('SERVER/a b?q=h\u{e9}#part')).url;\n\
             (await fetch('SERVER/', { method: 'post', headers: { 'X-Id': 7 }, body: 'h\u{e9}' })).status;\n\
             (await fetch('SERVER/', { method: 'PATCH', headers: [['content-type', 'a/b']], body: new Uint8Array([65, 66]).subarray(1) })).status;\n\
             (await fetch('SERVER/', { method: 'DELETE' })).status;",
            &["1 = SERVER/a%20b?q=h%C3%A9", "2 = 404", "3 = 404", "4 = 404"],
        );
        let requests = server.requests();
        assert!(requests[0].starts_with("GET /a%20b?q=h%C3%A9 HTTP/1.1\r\n"));
        assert!(requests[1].starts_with("POST / HTTP/1.1\r\n"));
        assert!(requests[1].contains("\r\nx-id: 7\r\n"));
        assert!(requests[1].contains("\r\ncontent-type: text/plain;charset=UTF-8\r\n"));
        assert!(requests[1].ends_with("\r\n\r\nh\u{e9}"));
        assert!(requests[2].starts_with("PATCH / HTTP/1.1\r\n"));
        assert!(requests[2].contains("\r\ncontent-type: a/b\r\n"));
        assert!(requests[2].ends_with("\r\n\r\nB"));
        assert!(requests[3].starts_with("DELETE / HTTP/1.1\r\n"));
    }

    #[test]
    fn a_failure_rejects_with_the_line_of_the_call() {
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let source = format!(
            "await fetch('http://{closed}').catch((e) => console.log(e instanceof TypeError));\n\
             const load = () =>\n  fetch('http://{closed}');\n\nawait load();"
        );
        let (entries, outcome) = run(
            &source,
            Options {
                auto_log: false,
                ..options()
            },
        );
        assert_eq!(outcome, Outcome::Completed);
        assert_eq!(describe(&entries[0]), "1 log true");
        assert_eq!(entries[1].line, Some(3));
        let text = entries[1].to_string();
        assert!(
            text.starts_with("Uncaught TypeError: fetch failed: "),
            "{text}"
        );
        assert!(text.contains("at load (line 3)"), "{text}");
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn requests_that_make_no_sense_are_refused() {
        let server = Server::start();
        server.check(
            "const why = (e) => `${e.name}: ${e.message}`;\n\
             await fetch('/data').catch(why);\n\
             await fetch('file:///etc/hosts').catch(why);\n\
             await fetch('SERVER', { body: 'x' }).catch(why);\n\
             await fetch('SERVER', { headers: { 'a b': 1 } }).catch(why);\n\
             await fetch('SERVER', { headers: { a: 'x\\r\\ny: z' } }).catch(why);\n\
             await fetch('SERVER', { redirect: 'maybe' }).catch(why);",
            &[
                "2 = TypeError: fetch failed: \"/data\" is not a valid URL, relative URL without a base",
                "3 = TypeError: fetch failed: file: is not supported",
                "4 = TypeError: A GET request cannot have a body",
                "5 = TypeError: \"a b\" is not a valid header name",
                "6 = TypeError: \"x\\r\\ny: z\" is not a valid header value",
                "7 = TypeError: redirect has to be one of follow, manual, error",
            ],
        );
        assert_eq!(server.requests(), [""; 0]);
    }

    #[test]
    fn redirects_are_followed_unless_the_script_objects() {
        Server::start().check(
            "const show = (r) => [r.status, r.url, r.redirected];\n\
             show(await fetch('SERVER/moved'));\n\
             show(await fetch('SERVER/moved', { redirect: 'manual' }));\n\
             await fetch('SERVER/moved', { redirect: 'error' }).catch((e) => e.name);",
            &[
                "2 = [200, \"SERVER/json\", true]",
                "3 = [302, \"SERVER/moved\", false]",
                "4 = TypeError",
            ],
        );
    }

    #[test]
    fn a_body_can_be_read_once() {
        Server::start().check(
            "const r = await fetch('SERVER/json');\n\
             const copy = r.clone();\n\
             r.bodyUsed;\n\
             await r.text();\n\
             r.bodyUsed;\n\
             await r.text().catch((e) => e.name);\n\
             (await copy.arrayBuffer()).byteLength;\n\
             await new Response('[1]').json();",
            &[
                "3 = false",
                "4 = {\"id\":1}",
                "5 = true",
                "6 = TypeError",
                "7 = 8",
                "8 = [1]",
            ],
        );
    }

    #[test]
    fn bad_json_is_reported_at_the_line_that_read_it() {
        Server::start().check(
            "const r = await fetch('SERVER/nothing');\n\nr.json().catch((e) => console.log(e.name));",
            &["3 = Promise {<pending>}", "3 log SyntaxError"],
        );
    }

    #[test]
    fn responses_and_headers_show_their_contents() {
        shows(
            "new Response('x', { status: 201, headers: { B: 1, a: 2 } })",
            "Response {status: 201, statusText: \"\", ok: true, url: \"\", redirected: false, \
             headers: Headers {a: \"2\", b: \"1\", \"content-type\": \"text/plain;charset=UTF-8\"}, \
             bodyUsed: false}",
        );
        shows(
            "[...new Headers({ B: 1, a: 2 })]",
            "[[\"a\", \"2\"], [\"b\", \"1\"]]",
        );
        shows("[Object.keys(Response), Object.keys(Headers)]", "[[], []]");
        shows("Object.getOwnPropertyNames(Response).length", "3");
    }

    #[test]
    fn timers_run_while_a_request_is_under_way() {
        Server::start().check(
            "fetch('SERVER/slow').then((r) => r.text()).then(console.log);\n\
             setTimeout(() => console.log('timer'), 20);",
            &[
                "1 = Promise {<pending>}",
                "2 = 1",
                "2 log timer",
                "1 log slow",
            ],
        );
    }

    #[test]
    fn waiting_for_a_response_does_not_use_up_the_time_limit() {
        let source = format!("(await fetch('{}/slow')).status", Server::start().url);
        let time_limit = Duration::from_millis(300);
        check_with(
            Options {
                time_limit,
                ..options()
            },
            &source,
            &["1 = 200"],
        );
    }

    #[test]
    fn many_requests_take_turns_and_all_arrive() {
        let server = Server::start();
        server.check(
            "const all = Array.from({ length: 40 }, () => fetch('SERVER/json').then((r) => r.json()));\n\
             (await Promise.all(all)).reduce((sum, { id }) => sum + id, 0);",
            &["2 = 40"],
        );
        assert_eq!(server.requests().len(), 40);
    }

    #[test]
    fn dropping_the_run_ends_the_wait_and_sends_nothing_more() {
        let server = Server::start();
        let (alive, ended) = mpsc::channel::<()>();
        let source = format!(
            "for (let i = 0; i < 30; i++) fetch('{}/slow'); setTimeout(() => console.log(1), 200)",
            server.url
        );
        let options = Options {
            auto_log: false,
            ..options()
        };
        let run = Run::start(source, options, move || {
            let _ = &alive;
        });
        assert!(matches!(run.next(), Some(Event::Entry(_))));
        drop(run);
        // All 30 would take five rounds of `SLOW`.
        let ended = ended.recv_timeout(2 * SLOW);
        assert_eq!(ended, Err(RecvTimeoutError::Disconnected));
        thread::sleep(SLOW);
        assert!(server.requests().len() <= 6);
    }
}
