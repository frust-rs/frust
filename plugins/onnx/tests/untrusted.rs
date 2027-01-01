//! Untrusted-model mode: the tests of each limit `SessionOptions::with_untrusted` claims. Fixtures: tests/fixtures/README.md.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use frust_onnx::{
    Accelerator, CoreMlUnits, OnnxError, Optimization, Provider, RunEvent, RunSink, Session,
    SessionOptions, Tensor, UntrustedLimits,
};
use support::{add_f32_bytes, add_f32_path, row};

/// Far more iterations of `slow_loop` than any deadline here allows.
const ENDLESS: i64 = 1_000_000_000_000;
const SHORT_DEADLINE: Duration = Duration::from_millis(200);
/// Generous for a loaded machine, and nothing like the hours an unlimited run would take.
const PROMPTLY: Duration = Duration::from_secs(5);

fn fixture(name: &str) -> PathBuf {
    add_f32_path().with_file_name(name)
}

fn untrusted(limits: UntrustedLimits) -> SessionOptions {
    SessionOptions::default().with_untrusted(limits)
}

fn load(name: &str, limits: UntrustedLimits) -> Result<Session, OnnxError> {
    Session::from_file_with(fixture(name), &untrusted(limits))
}

fn limits() -> UntrustedLimits {
    UntrustedLimits::default()
}

fn floats(values: &[f32]) -> Tensor {
    Tensor::from_f32([values.len()], values.to_vec()).expect("a flat tensor")
}

fn loop_inputs(trips: i64) -> [(&'static str, Tensor); 2] {
    let trips = Tensor::from_i64([], vec![trips]).expect("a scalar");
    [("x", floats(&[1.0])), ("trips", trips)]
}

fn sum_of(session: &Session) -> Vec<f32> {
    let outputs = session
        .run_blocking(&[("a", row([1.0, 2.0, 3.0])), ("b", row([10.0, 20.0, 30.0]))])
        .expect("the add model runs");
    outputs[0].1.as_f32().expect("sum is f32").to_vec()
}

#[track_caller]
fn assert_too_large<T: std::fmt::Debug>(result: Result<T, OnnxError>, over: u64) {
    match result {
        Err(OnnxError::TooLarge { limit, .. }) => assert_eq!(limit, over),
        other => panic!("expected TooLarge, got {other:?}"),
    }
}

/// A file in a directory of its own, removed on drop.
struct TempFile(PathBuf);

impl TempFile {
    fn new(tag: &str, contents: &[u8]) -> Self {
        Self::named(tag, "model.onnx", contents)
    }

    fn named(tag: &str, name: &str, contents: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("frust-onnx-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp directory");
        let path = dir.join(name);
        std::fs::write(&path, contents).expect("a temp file");
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().expect("made with a parent"));
    }
}

/// Runs the calling test, named `test`, again in a process of its own started in `cwd`, for a
/// body that depends on process-wide state. True in that process, false (after it succeeded) in
/// the one that started it.
fn in_own_process(test: &str, cwd: &Path) -> bool {
    const MARKER: &str = "FRUST_ONNX_UNTRUSTED_CHILD";
    if std::env::var_os(MARKER).is_some() {
        return true;
    }
    let output = Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", test, "--nocapture"])
        .current_dir(cwd)
        .env(MARKER, "1")
        .output()
        .expect("the test binary starts");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

#[test]
fn limits_have_defaults_and_round_trip() {
    assert_eq!(SessionOptions::default().untrusted, None);
    assert_eq!(limits().max_model_bytes, 512 * 1024 * 1024);
    assert_eq!(limits().max_tensor_bytes, 256 * 1024 * 1024);
    assert_eq!(limits().run_deadline, Duration::from_secs(30));
    let custom = limits()
        .with_max_model_bytes(1)
        .with_max_tensor_bytes(2)
        .with_run_deadline(Duration::MAX);
    assert_eq!((custom.max_model_bytes, custom.max_tensor_bytes), (1, 2));
    assert_eq!(untrusted(custom.clone()).untrusted, Some(custom));
}

#[test]
fn a_normal_model_gives_the_same_output_as_in_normal_mode() {
    let normal = sum_of(&support::add_f32_session());
    // The longest deadline must not overflow the clock.
    let options = untrusted(limits().with_run_deadline(Duration::MAX));
    let file = Session::from_file_with(add_f32_path(), &options).expect("loads from its file");
    let bytes = Session::from_bytes_with(&add_f32_bytes(), &options).expect("loads from bytes");
    assert_eq!(file.options(), &options);
    for session in [file, bytes] {
        for _ in 0..3 {
            assert_eq!(sum_of(&session), normal);
        }
    }
}

#[test]
fn a_model_over_the_size_limit_is_refused_and_one_at_it_loads() {
    let model = add_f32_bytes();
    let size = model.len() as u64;
    let exact = untrusted(limits().with_max_model_bytes(size));
    let short = untrusted(limits().with_max_model_bytes(size - 1));
    Session::from_file_with(add_f32_path(), &exact).expect("a file at the limit loads");
    Session::from_bytes_with(&model, &exact).expect("bytes at the limit load");
    assert_too_large(Session::from_file_with(add_f32_path(), &short), size - 1);
    assert_too_large(Session::from_bytes_with(&model, &short), size - 1);
}

/// The file cannot be opened at all, so any attempt to read it would be a `Load` error.
#[cfg(unix)]
#[test]
fn an_oversized_file_is_refused_without_being_opened() {
    use std::os::unix::fs::PermissionsExt;

    let model = add_f32_bytes();
    let size = model.len() as u64;
    let file = TempFile::new("unreadable", &model);
    std::fs::set_permissions(&file.0, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let short = untrusted(limits().with_max_model_bytes(size - 1));
    assert_too_large(Session::from_file_with(&file.0, &short), size - 1);

    if std::fs::File::open(&file.0).is_ok() {
        eprintln!("running as a user file modes do not bind; the control is skipped");
        return;
    }
    let exact = untrusted(limits().with_max_model_bytes(size));
    match Session::from_file_with(&file.0, &exact) {
        Err(OnnxError::Load { path, .. }) => assert_eq!(path.as_deref(), Some(&*file.0)),
        other => panic!("an unreadable file is a Load error, got {other:?}"),
    }
}

/// A device reports no size, so the size check alone would let it through.
#[cfg(unix)]
#[test]
fn a_path_that_is_not_a_regular_file_is_refused() {
    for path in ["/dev/zero", "/"] {
        match Session::from_file_with(path, &untrusted(limits())) {
            Err(OnnxError::Load { reason, .. }) => {
                assert!(reason.contains("not a regular file"), "{path}: {reason}");
            }
            other => panic!("{path}: expected Load, got {other:?}"),
        }
    }
}

/// Every model that names `external_data.bin` beside it: by size, then by where in the model the
/// reference is.
const BESIDE: [&str; 6] = [
    "external_data.onnx",
    "external_data_small.onnx",
    "external_data_constant.onnx",
    "external_data_function.onnx",
    "external_data_subgraph.onnx",
    "external_data_sparse.onnx",
];
const WEIGHTS: &str = "external_data.bin";
const LEVELS: [Optimization; 3] = [
    Optimization::Basic,
    Optimization::Extended,
    Optimization::All,
];
/// In the runtime's message when it looked in the folder the crate gave it, and nowhere else.
const IN_NO_FOLDER: &str = "frust-onnx-no-external-data";
/// In the runtime's message when it refused an absolute path as such.
const ABSOLUTE: &str = "Absolute path not allowed";

fn weights() -> Vec<u8> {
    std::fs::read(fixture(WEIGHTS)).expect("the weights")
}

/// The bytes of `external_data_template.onnx` with `location` in place of its placeholder. The
/// length is part of the format, so the first `/` is repeated to fill it.
fn model_naming(location: &str) -> Vec<u8> {
    let placeholder = [b'@'; 255];
    let mut model = std::fs::read(fixture("external_data_template.onnx")).expect("the template");
    let padding = "/".repeat(placeholder.len() - location.len() + 1);
    let location = location.replacen('/', &padding, 1);
    let at = model
        .windows(placeholder.len())
        .position(|window| window == placeholder)
        .expect("the placeholder");
    model[at..at + placeholder.len()].copy_from_slice(location.as_bytes());
    model
}

/// `model` is refused in untrusted mode at every level, from bytes and from a file, with `why` in
/// the message: an unrelated failure is not a refusal.
#[track_caller]
fn assert_external_data_refused(what: &str, model: &[u8], why: &str) {
    let tag = format!("external-{:?}", std::thread::current().id());
    let file = TempFile::new(&tag, model);
    for level in LEVELS {
        let options = untrusted(limits()).with_optimization(level);
        for (from, result) in [
            (None, Session::from_bytes_with(model, &options)),
            (Some(&file.0), Session::from_file_with(&file.0, &options)),
        ] {
            match result {
                Err(OnnxError::Load { path, reason }) => {
                    assert_eq!(path.as_ref(), from);
                    assert!(reason.contains(why), "{what} at {level:?}: {reason}");
                }
                other => panic!("{what} at {level:?}: expected Load, got {other:?}"),
            }
        }
    }
}

#[track_caller]
fn assert_reads_weights(session: &Session) {
    let outputs = session
        .run_blocking(&[("x", floats(&[1.0, 2.0, 3.0]))])
        .expect("runs");
    let joined = outputs[0].1.as_f32().expect("f32");
    assert_eq!(joined[..3], [1.0, 2.0, 3.0]);
    assert!(joined.len() > 3 && joined[3..].iter().all(|&value| value == 7.0));
}

/// The control of the refusals: without the untrusted mode, the file is found.
#[track_caller]
fn assert_found_in_normal_mode(what: &str, model: &[u8]) {
    let session = Session::from_bytes(model).unwrap_or_else(|err| panic!("{what}: {err}"));
    assert_reads_weights(&session);
}

#[test]
fn external_data_in_the_working_directory_is_refused() {
    if !in_own_process(
        "external_data_in_the_working_directory_is_refused",
        &fixture(""),
    ) {
        return;
    }
    assert!(Path::new(WEIGHTS).is_file(), "in the working directory");
    for name in BESIDE {
        let model = std::fs::read(fixture(name)).expect("a fixture");
        // From memory the small one fails in an optimizer pass in normal mode too.
        if name != "external_data_small.onnx" {
            assert_found_in_normal_mode(name, &model);
        }
        assert_external_data_refused(name, &model, IN_NO_FOLDER);
    }
}

#[test]
fn external_data_beside_the_model_still_loads_in_normal_mode_only() {
    for level in LEVELS {
        let normal = SessionOptions::default().with_optimization(level);
        for name in ["external_data.onnx", "external_data_small.onnx"] {
            let session = Session::from_file_with(fixture(name), &normal).expect("loads");
            assert_reads_weights(&session);
            let guarded = normal.clone().with_untrusted(limits());
            let result = Session::from_file_with(fixture(name), &guarded);
            assert!(
                matches!(result, Err(OnnxError::Load { .. })),
                "{name} at {level:?}: {result:?}"
            );
        }
    }
}

#[test]
fn external_data_in_a_parent_directory_is_refused() {
    let file = TempFile::named("parent", WEIGHTS, &weights());
    let below = file.0.with_file_name("below");
    std::fs::create_dir_all(&below).expect("a directory");
    if !in_own_process("external_data_in_a_parent_directory_is_refused", &below) {
        return;
    }
    assert!(Path::new("..").join(WEIGHTS).is_file(), "in the parent");
    let model = std::fs::read(fixture("external_data_parent.onnx")).expect("a fixture");
    assert_external_data_refused("a `..` path", &model, IN_NO_FOLDER);
}

/// The runtime refuses this one in normal mode too.
#[test]
fn external_data_at_an_absolute_path_is_refused() {
    let file = TempFile::named("absolute", WEIGHTS, &weights());
    let location = file.0.to_str().expect("UTF-8").replace('\\', "/");
    let model = model_naming(&location);
    assert_external_data_refused(&location, &model, ABSOLUTE);
    let normal = Session::from_bytes(&model);
    assert!(
        matches!(&normal, Err(OnnxError::Load { reason, .. }) if reason.contains(ABSOLUTE)),
        "{normal:?}"
    );
}

/// The working directory of a mobile app: every file it can read has a relative path, and a `..`
/// leads nowhere else.
#[cfg(unix)]
#[test]
fn external_data_is_refused_when_the_working_directory_is_the_root() {
    if !in_own_process(
        "external_data_is_refused_when_the_working_directory_is_the_root",
        Path::new("/"),
    ) {
        return;
    }
    let file = TempFile::named("root", WEIGHTS, &weights());
    let path = file.0.canonicalize().expect("the weights' real path");
    let below_root = path.to_str().expect("UTF-8").trim_start_matches('/');
    for location in [below_root.to_owned(), format!("../{below_root}")] {
        let model = model_naming(&location);
        assert_found_in_normal_mode(&location, &model);
        assert_external_data_refused(&location, &model, IN_NO_FOLDER);
    }
    // Out of the folder the crate gives the runtime, and back to the file.
    let location = format!("../../../{below_root}");
    assert_external_data_refused(&location, &model_naming(&location), IN_NO_FOLDER);
}

#[test]
fn every_accelerator_runs_on_the_cpu() {
    for wanted in [
        Accelerator::Auto,
        Accelerator::CoreMl(CoreMlUnits::All),
        Accelerator::Xnnpack,
    ] {
        let options = untrusted(limits()).with_accelerator(wanted);
        let session = Session::from_file_with(add_f32_path(), &options).expect("loads on the CPU");
        assert_eq!(session.provider(), Provider::Cpu, "{wanted:?}");
        let strict = options.with_strict_accelerator(true);
        let result = Session::from_file_with(add_f32_path(), &strict);
        if wanted == Accelerator::Auto {
            assert_eq!(result.expect("Auto is no choice").provider(), Provider::Cpu);
        } else {
            assert!(
                matches!(result, Err(OnnxError::Unsupported(_))),
                "{wanted:?}: {result:?}"
            );
        }
    }
}

#[test]
fn an_operator_from_an_unknown_domain_fails_to_load() {
    match load("unknown_operator.onnx", limits()) {
        Err(OnnxError::Load { path, reason }) => {
            assert_eq!(path, Some(fixture("unknown_operator.onnx")));
            assert!(reason.contains("example.unknown"), "{reason}");
        }
        other => panic!("expected Load, got {other:?}"),
    }
}

/// `ort` adds operators to a session only through these builder methods.
#[test]
fn no_source_file_registers_custom_operators() {
    fn scan(dir: &Path, scanned: &mut usize) {
        for entry in std::fs::read_dir(dir).expect("a source directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                scan(&path, scanned);
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("a source file");
            for call in ["with_operator_library", "with_extensions", "with_operators"] {
                assert!(!source.contains(call), "{} has {call}", path.display());
            }
            *scanned += 1;
        }
    }
    let mut scanned = 0;
    scan(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut scanned,
    );
    assert!(scanned > 10, "only {scanned} files scanned");
}

#[test]
fn static_tensors_over_the_limit_fail_the_load() {
    const SIZE: u64 = 1024 * 1024 * 4;
    for name in ["huge_static_input.onnx", "huge_static_output.onnx"] {
        load(name, limits().with_max_tensor_bytes(SIZE)).expect("at the limit it loads");
        assert_too_large(
            load(name, limits().with_max_tensor_bytes(SIZE - 1)),
            SIZE - 1,
        );
    }
}

#[test]
fn a_static_size_that_overflows_fails_the_load() {
    Session::from_file(fixture("overflowing_static_input.onnx")).expect("the runtime accepts it");
    let widest = limits().with_max_tensor_bytes(u64::MAX);
    assert_too_large(load("overflowing_static_input.onnx", widest), u64::MAX);
}

#[test]
fn a_run_refuses_an_input_over_the_limit() {
    let session = load("dynamic_input.onnx", limits().with_max_tensor_bytes(16))
        .expect("a dynamic shape passes the load");
    let outputs = session
        .run_blocking(&[("x", floats(&[1.0; 4]))])
        .expect("16 bytes fit");
    assert_eq!(outputs[0].1.as_f32(), Some(&[-1.0; 4][..]));
    assert_too_large(session.run_blocking(&[("x", floats(&[1.0; 5]))]), 16);
}

#[test]
fn a_dynamic_output_over_the_limit_is_refused_after_the_run() {
    let session = load("dynamic_output.onnx", limits().with_max_tensor_bytes(16))
        .expect("a dynamic shape passes the load");
    let run = |count: i64| {
        let shape = Tensor::from_i64([1], vec![count]).expect("one dimension");
        session.run_blocking(&[("x", floats(&[2.0])), ("shape", shape)])
    };
    assert_eq!(run(4).expect("fits")[0].1.as_f32(), Some(&[2.0; 4][..]));
    assert_too_large(run(5), 16);
}

#[test]
fn a_blocking_run_ends_at_its_deadline_and_the_session_stays_usable() {
    let short = limits().with_run_deadline(SHORT_DEADLINE);
    let session = load("slow_loop.onnx", short.clone()).expect("the loop loads");
    for _ in 0..2 {
        let started = Instant::now();
        let outcome = session.run_blocking(&loop_inputs(ENDLESS));
        let took = started.elapsed();
        assert_eq!(
            outcome,
            Err(OnnxError::DeadlineExceeded {
                deadline: SHORT_DEADLINE
            })
        );
        assert!(took >= SHORT_DEADLINE && took < PROMPTLY, "{took:?}");

        let outputs = session
            .run_blocking(&loop_inputs(3))
            .expect("the same session runs again");
        assert_eq!(outputs[0].1.as_f32(), Some(&[4.0][..]));
    }
    let fresh = load("slow_loop.onnx", short).expect("the loop loads again");
    fresh
        .run_blocking(&loop_inputs(3))
        .expect("a fresh session runs");
}

#[test]
fn a_worker_run_ends_at_its_deadline() {
    let short = limits().with_run_deadline(SHORT_DEADLINE);
    let session = Arc::new(load("slow_loop.onnx", short).expect("the loop loads"));
    let seen: Arc<Mutex<Vec<RunEvent>>> = Arc::default();
    let record = Arc::clone(&seen);
    let sink: RunSink = Arc::new(move |event| record.lock().unwrap().push(event));
    let inputs = |trips| loop_inputs(trips).map(|(name, tensor)| (name.to_owned(), tensor));
    let started = Instant::now();
    session.run(inputs(ENDLESS).into(), Arc::clone(&sink));
    session.run(inputs(3).into(), sink).wait();
    assert!(started.elapsed() < PROMPTLY);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(
        seen[0],
        RunEvent::Error(OnnxError::DeadlineExceeded {
            deadline: SHORT_DEADLINE
        })
    );
    assert!(matches!(seen[1], RunEvent::Done(_)), "{seen:?}");
}

#[test]
fn a_cancel_before_the_deadline_is_still_a_cancel() {
    let session = Arc::new(load("slow_loop.onnx", limits()).expect("the loop loads"));
    let seen: Arc<Mutex<Vec<RunEvent>>> = Arc::default();
    let record = Arc::clone(&seen);
    let sink: RunSink = Arc::new(move |event| record.lock().unwrap().push(event));
    let inputs = loop_inputs(ENDLESS).map(|(name, tensor)| (name.to_owned(), tensor));
    let handle = session.run(inputs.into(), sink);
    std::thread::sleep(Duration::from_millis(50));
    handle.cancel();
    handle.wait();
    assert_eq!(*seen.lock().unwrap(), [RunEvent::Cancelled]);
}

/// Counted by name through /proc, in a process of its own so that no other test's session
/// counts. Other systems have no such list; the thread is joined on drop everywhere.
#[cfg(target_os = "linux")]
#[test]
fn each_session_has_one_watchdog_thread_and_none_outlives_it() {
    fn watchdogs() -> usize {
        std::fs::read_dir("/proc/self/task")
            .expect("the thread list")
            .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
            .filter(|name| name.trim_end() == "frust-onnx-wdog")
            .count()
    }
    // A thread names itself a moment after it starts, and its /proc entry goes a moment after it
    // is joined: wait for the count, then see that it holds.
    #[track_caller]
    fn assert_watchdogs(expected: usize, when: &str) {
        let give_up = Instant::now() + Duration::from_secs(5);
        while watchdogs() != expected && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(watchdogs(), expected, "{when}");
    }

    if !in_own_process(
        "each_session_has_one_watchdog_thread_and_none_outlives_it",
        Path::new("."),
    ) {
        return;
    }
    let normal = support::add_f32_session();
    sum_of(&normal);
    assert_watchdogs(0, "normal mode starts none");

    let open = || load("slow_loop.onnx", limits().with_run_deadline(SHORT_DEADLINE));
    let (one, two) = (open().expect("loads"), open().expect("loads"));
    assert_watchdogs(0, "started by the first run");
    for _ in 0..20 {
        one.run_blocking(&loop_inputs(3)).expect("runs");
    }
    assert_watchdogs(1, "one thread whatever the number of runs");
    two.run_blocking(&loop_inputs(ENDLESS))
        .expect_err("over its deadline");
    assert_watchdogs(2, "one per session");
    drop(one);
    assert_watchdogs(1, "the first session is gone");
    drop(two);
    assert_watchdogs(0, "both sessions are gone");
}
