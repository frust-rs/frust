# frust-llm

On-device language models for Frust apps, over [llama.cpp](https://github.com/ggml-org/llama.cpp):
streamed text, image input, JSON constrained by a schema, reuse of an evaluated prompt prefix, and
cancel.

**Feasibility gate, API unstable.** This crate proves those mechanisms; it is not a product API. It
is not published and depends on no other Frust crate.

It lives in its own workspace, which the root workspace excludes. Initialise the llama.cpp submodule
once, then run every command from `plugins/llm`. [sys/README.md](sys/README.md) lists the build
tools and the supported targets.

```
git submodule update --init --checkout --depth 1 plugins/llm/sys/llama.cpp   # from the repository root
```

## Generate text

```rust,ignore
use frust_llm::{
    ChatMessage, Event, LlmModel, LoadOptions, Prompt, Request, Role, Session, SessionOptions,
};

let model = LlmModel::load("model.gguf", &LoadOptions::default())?; // blocks: use a background thread
let session = Session::new(&model, &SessionOptions::default())?;

let prompt = Prompt::Chat(vec![ChatMessage::new(Role::User, "Name three rivers.")]);
let handle = session.generate(Request::new(prompt), |event| match event {
    Event::Token(text) => print!("{text}"),
    Event::Done(stats) => println!("\n{:.0} tokens per second", stats.tokens_per_second()),
    Event::Error(error) => eprintln!("{error}"),
    Event::Cancelled => println!("\ncancelled"),
});
// handle.cancel() stops it.
```

- A session owns one thread and one context. `generate` returns at once, and requests run in order.
- The sink runs on the session's thread. It must not block, and must not drop or call the session.
- A request ends with exactly one of `Done`, `Error` or `Cancelled`. Dropping the session cancels
  what is left and waits for the thread.
- Generation stops at the model's end token, `max_tokens`, a stop string, a full context, or when a
  grammar allows nothing more. A grammar that is complete but can continue, such as `[0-9]+`, lets
  the model decide.
- A chat uses the template in the model file when llama.cpp recognises it, and ChatML otherwise.
  Text such as `<|im_end|>` inside a message becomes a control token: filter untrusted content.

### Prefix reuse

The next request in a session evaluates only what differs from the last one. Keep the fixed part of a
prompt first. The documentation of `Session` lists what loses the prefix.

Images count as part of the prefix, and are compared by a hash of their pixels. A new image after an
unchanged text evaluates only what starts at the image.

Recurrent and hybrid models, such as Qwen3.5, cannot drop the end of their memory. For them the
session saves a copy of the state before the first image (19 MiB for Qwen3.5 0.8B) and goes back to
that. So keep the whole fixed part before the first image.

Reuse is exact. But a different reused prefix splits a prompt into other batches, and their rounding
can change a close pick, even in greedy mode.

## Ask about images

Load the model with the projector file (`mmproj`) published next to it, and put one marker per image
into the prompt:

```rust,ignore
let model = LlmModel::load_with_projector("model.gguf", "mmproj.gguf", &LoadOptions::default())?;

let text = format!("{IMAGE_MARKER}What is on this photo?");
let mut request = Request::new(Prompt::Chat(vec![ChatMessage::new(Role::User, text)]));
request.images = vec![ImageInput { width, height, rgba }]; // width * height * 4 bytes
```

- The pixels are RGBA with straight alpha. They are composited on white, because vision models take
  no alpha. Decode and scale a photo before: the model scales it to its own size anyway.
- Remove the marker from untrusted text.
- Cancel also stops the image encoder within tens of milliseconds.
- `Stats` holds the image count, the image tokens and the encode time.
- Sessions of one model share the encoder and take turns.
- llama.cpp marks its `mtmd` library as experimental. Models that need all tokens of an image in one
  batch, such as Gemma 3, get a larger batch, but that path is untested.

`estimate_memory(model, projector, context_tokens)` adds up file sizes, the cache and a fixed
allowance, so an app can refuse before it loads. Its documentation has the formula.

## Constrain the output

`Constraint::Schema` takes a JSON Schema, and `Constraint::Grammar` a
[GBNF](sys/llama.cpp/grammars/README.md) grammar. The `schema` module documents the supported
subset; anything else is an error that names the keyword and its path.

```rust,ignore
request.constraint = Constraint::Schema(serde_json::json!({
    "type": "array", "minItems": 1, "maxItems": 12,
    "items": {"oneOf": [
        {"type": "object", "additionalProperties": false, "required": ["tool", "x", "y"],
         "properties": {"tool": {"const": "move_to"}, "x": {"type": "number"},
                        "y": {"type": "number"}, "speed": {"type": "number"}}},
        {"type": "object", "additionalProperties": false, "required": ["tool"],
         "properties": {"tool": {"const": "clear"}}}
    ]}
}));
```

- The grammar guarantees the form, not good sense, and the model does not see the schema: describe
  the format in the prompt too.
- Members come in schema order, so put the discriminator first. The crate turns on `serde_json`'s
  `preserve_order` feature for this, which then applies to the whole app.
- `max_tokens` can still cut the JSON off: check `Stats::stop_reason`. Strings and arrays without an
  upper bound make that likely.
- llama.cpp prints where a hand-written grammar is wrong to stderr, not to the log.

## Embed text

`LlmModel::embed` returns one normalised vector per text. It is a check for later work: it blocks,
creates a context per call, and adds none of the prefixes some models expect.

## Linking

A desktop app needs nothing: cargo passes the link lines on. On iOS, Xcode links the app's static
library, which carries no cargo link lines. The frust scaffold needs two more entries in **each** of
the three `OTHER_LDFLAGS` lists (Debug, Release, Profile) of
`ios/Runner.xcodeproj/project.pbxproj`, after `UIKit`:

```
					"-framework",
					Accelerate,
					"-lc++",
```

Without the first, `_vDSP_maxv` and nine other `vDSP` symbols are missing. Without the second, a
project with a deployment target of 17.0 misses the C++ standard library. At the scaffold's 15.1 it
links anyway, through Swift's compatibility libraries. Metal and Foundation come with the scaffold,
and MetalKit is not needed. The app needs no environment variable and no entitlement.

The model files are not part of the app. For the measurements they were copied into its container:

```
xcrun devicectl device copy to --device <udid> --domain-type appDataContainer \
  --domain-identifier <bundle id> --source model.gguf --destination Documents/model.gguf
```

## Platform status

The times are for the gate prompt, which [Images](#images) explains: time to first token, then total.
The Linux cells are ranges, all others are medians of three runs.

| Platform | Status | SmolVLM 500M, cold | SmolVLM 500M, cached | Qwen3.5 0.8B, cold | Qwen3.5 0.8B, cached |
|---|---|---|---|---|---|
| Linux x86_64, CPU | Measured, see below | 8.3 to 8.5 s, 9.3 to 9.6 s | 2.0 to 2.1 s, 2.7 to 2.8 s | 7.6 to 8.0 s, 8.7 to 9.2 s | 1.4 to 1.5 s, 2.7 to 2.8 s |
| Android arm64-v8a, OnePlus 9 (LE2115), 8 GB, Android 15 | Measured, see [Android](#android) | 35.4 s, 38.5 s | 9.8 s, 11.9 s | 44.1 s, 47.8 s | 9.2 s, 13.0 s |
| Android arm64-v8a, Pixel 4, 6 GB, Android 13 | Measured, see [Android](#android) | 53.5 s, 58.1 s | 14.9 s, 18.6 s | 61.1 s, 66.1 s | 13.1 s, 18.7 s |
| iOS arm64, iPhone 13 mini, 4 GB, iOS 27.4, Metal | Measured, see [Apple](#apple) | 4.3 s, 5.9 s | 1.1 s, 2.2 s | 5.2 s, 7.4 s | 0.96 s, 3.2 s |
| iOS Simulator, iPhone 17, iOS 27.2, CPU | Measured, see [Apple](#apple) | 5.4 s, 6.8 s | 1.8 s, 2.7 s | 5.5 s, 6.4 s | 1.2 s, 2.1 s |
| macOS arm64, Apple M4, Metal | Measured, see [Apple](#apple) | 1.2 s, 1.7 s | 0.31 s, 0.65 s | 1.6 s, 2.3 s | 0.29 s, 1.0 s |

Linux row: Intel Core i5-12600, 94 GB RAM, Linux 6.18, llama.cpp `b13887`, 6 threads, release build,
January 2027. The language model is Qwen2.5 0.5B Instruct Q4_K_M. A range covers two runs.

| Measurement | Linux x86_64, CPU |
|---|---|
| Generation, no constraint | 102 to 104 tokens per second |
| Generation, handwritten grammar (3,012 bytes) | 90 tokens per second |
| Generation, grammar from the schema (2,968 bytes) | 90 to 95 tokens per second |
| Grammar overhead | 9 to 13 % |
| Constrained outputs that parse and match the schema | 50 of 50, 21 tools |
| Cancel after the first token | under 2 ms |
| Cancel while a prompt of 3,087 tokens (8 to 11 s) is evaluated | under 4 ms |
| Prompt of 2,578 tokens, first time | 6.8 to 9.4 s |
| The same with 2,573 tokens reused | 33 to 40 ms |
| Embedding, bge-small-en-v1.5 F16 | 384 values, 3.5 ms per sentence |
| Embedding, EmbeddingGemma 300M Q8_0 | 768 values, 13 ms per sentence |

EmbeddingGemma loads and passes the same similarity check as bge-small: related sentences score 0.83
and unrelated ones at most 0.17. Time per sentence includes creating the context, shared by three
short sentences.

### Images

Same machine and build. The gate prompt is a fixed instruction with a tool list (2,799 or more
tokens), one image of 512 by 512 pixels, a few numbers and a short request; the reply is two tool
calls constrained by a schema. [tests/README.md](tests/README.md) describes it. A range covers three
runs.

| Measurement | SmolVLM 500M Instruct, Q8_0 | Qwen3.5 0.8B, Q4_0 |
|---|---|---|
| Projector | its `mmproj`, Q8_0 | its `mmproj`, Q8_0 |
| Tokens per image | 128, in two slices | 256 |
| Image encode time | 1.07 to 1.14 s | 0.55 to 0.66 s |
| Short question, one image: time to first token | 1.34 s | 1.08 to 1.15 s |
| Short question, one image: generation | about 127 tokens per second | 78 to 82 tokens per second |
| Gate prompt cold: evaluated, reused | 3,099, 0 | 3,118, 0 |
| Gate prompt cold: time to first token, total | 8.3 to 8.5 s, 9.3 to 9.6 s | 7.6 to 8.0 s, 8.7 to 9.2 s |
| Gate prompt cached, new image: evaluated, reused | 192, 2,905 | 317, 2,799 |
| Gate prompt cached: time to first token, total | 2.0 to 2.1 s, 2.7 to 2.8 s | 1.4 to 1.5 s, 2.7 to 2.8 s |
| Gate prompt with a second image: evaluated, reused | 194, 3,037 | 575, 2,799 |
| Gate prompt with a second image: time to first token, total | 2.0 to 2.2 s, 2.8 to 2.9 s | 2.7 to 2.9 s, 4.0 to 4.2 s |
| Gate prompt: generation | 67 to 72 tokens per second | 62 to 65 tokens per second |
| Peak resident memory, context of 8,192 | 970 MiB | 1,331 MiB |
| Memory estimate | 1,140 MiB | 1,331 MiB |

- Totals count from the evaluation of the prompt, without scaling the image.
- The peak is `ru_maxrss` from `getrusage`, over a whole run of the gate test.
- The estimate for Qwen3.5 matches by chance. It is 270 MiB too high for the cache, because only 6
  of 24 layers have one. It leaves out a 267 MiB copy of the 4-bit weights that llama.cpp makes on
  the CPU.
- SmolVLM's answers match a small schema 20 times out of 20, and 18 of them name the right colour.
  The form of its tool calls is right, but their content is poor.
- A cancel while the image is encoded took 18 to 24 ms.

**Qwen3.5 runs and describes the image.** llama.cpp's documentation does not list this family as
supported, but `b13887` loads the smallest published model with its projector. It named the red
square on the left and the black circle on the right.

A LoRA adapter also works: one trained on Shakespeare changes the output of a 15M story model, and
at strength 0 the output is the original. There is no public API for it yet.

### Android

Both phones run a release app made with `frust create`, on the CPU with 4 threads, llama.cpp `b13887`,
January 2027. Every number is the median of three runs. The default build targets every arm64-v8a
device (`armv8-a`). The second number of a cell, where there is one, is a build with
`GGML_CPU_ARM_ARCH=armv8.2-a+dotprod`, which both phones support and older devices crash on.

The answers describe the picture as on the desktop: a red square and a black circle. Greedy answers to
the gate prompt are the same text, except where Qwen3.5 or the `dotprod` build rounds a close pick
differently.

| SmolVLM 500M Instruct, Q8_0 | OnePlus 9 (LE2115) | Pixel 4 |
|---|---|---|
| Memory as Android reports it | 7.1 GiB | 5.3 GiB |
| Image encode time | 6.2 s, 6.3 s | 9.3 s, 7.9 s |
| Short question, one image: time to first token | 6.7 s, 6.6 s | 10.1 s, 8.6 s |
| Short question, one image: generation | 55, 56 tokens per second | 40, 36 tokens per second |
| Gate prompt cold (3,099 evaluated): prompt | 106, 162 tokens per second | 70, 106 tokens per second |
| Gate prompt cold: time to first token | 35.4 s, 25.4 s | 53.5 s, 37.1 s |
| Gate prompt cold: total | 38.5 s, 28.7 s | 58.1 s, 42.3 s |
| Gate prompt cached (192 evaluated, 2,905 reused): time to first token | 9.8 s, 9.2 s | 14.9 s, 12.7 s |
| Gate prompt cached: total | 11.9 s, 11.4 s | 18.6 s, 16.4 s |
| With a second image (194 evaluated, 3,037 reused): time to first token | 10.0 s, 9.4 s | 17.8 s, 13.0 s |
| With a second image: total | 12.2 s, 11.7 s | 21.5 s, 16.8 s |
| Gate prompt: generation | 23, 22 tokens per second | 14 to 15, 13 tokens per second |
| Peak memory of the app: proportional, resident | 1,372 MiB, 1,443 MiB | 1,391 MiB, 1,411 MiB |

| Qwen3.5 0.8B, Q4_0 | OnePlus 9 (LE2115) | Pixel 4 |
|---|---|---|
| Image encode time | 4.2 s, 3.3 s | 4.8 s, 4.1 s |
| Short question, one image: time to first token | 7.4 s, 4.9 s | 9.7 s, 6.3 s |
| Short question, one image: generation | 32, 34 tokens per second | 22, 23 tokens per second |
| Gate prompt cold (3,118 evaluated): prompt | 78, 149 tokens per second | 56, 108 tokens per second |
| Gate prompt cold: time to first token | 44.1 s, 24.3 s | 61.1 s, 33.2 s |
| Gate prompt cold: total | 47.8 s, 27.6 s | 66.1 s, 37.8 s |
| Gate prompt cached (317 evaluated, 2,799 reused): time to first token | 9.2 s, 6.1 s | 13.1 s, 8.0 s |
| Gate prompt cached: total | 13.0 s, 9.5 s | 18.7 s, 12.8 s |
| With a second image (575 evaluated, 2,799 reused): time to first token | 17.0 s, 11.5 s | 24.6 s, 15.7 s |
| With a second image: total | 20.9 s, 15.0 s | 30.2 s, 21.3 s |
| Gate prompt: generation | 21, 22 tokens per second | 14 to 15, 13 to 16 tokens per second |
| Peak memory of the app: proportional, resident | 1,590 MiB, 1,686 MiB | 1,612 MiB, 1,655 MiB |

- The encode time is for the image of the cold request. Later requests on a warm Pixel 4 took up to
  11.4 s with SmolVLM and 5.9 s with Qwen3.5.
- A faster image encoder in the `dotprod` build is real for Qwen3.5 only. SmolVLM's needed 8.0 s on
  a cool Pixel 4 in the default build too.
- Prompt speed is without the image encoder.
- The peak memory rows are the default build; the `dotprod` build differs by less than 5 MiB. They
  are `TOTAL PSS` of `dumpsys meminfo`, sampled every 16 seconds or so, and `VmHWM`. The app
  without a model uses about 100 MiB of them.
- `estimate_memory` is 130 to 170 MiB too low here, even without the app itself: on arm64 llama.cpp
  also copies 8-bit weights into a faster layout, not only 4-bit ones. Leave a margin before a load.
- The 260K story model generates 200 tokens in under half a second on both phones, which is too short
  to compare: 1,038 to 2,307 tokens per second on the OnePlus 9 and 519 to 1,113 on the Pixel 4.
- A cancel took at most 2.1 ms during the reply, 25 ms during the prompt and 166 ms during the image
  encoder.

Size and build, with the NDK 28.2:

| Measurement | Without the plugin | With the plugin |
|---|---|---|
| Release `.so`, arm64-v8a | 10,826,240 bytes | 17,360,704 bytes |
| Release APK, arm64-v8a only | 11,254,032 bytes | 17,788,496 bytes |

The `dotprod` build is 5,392 bytes smaller. A clean `cargo ndk -t arm64-v8a build --release` of this
workspace took 35 s on the desktop above, at a load average of 3. The `.so` has LOAD segments aligned
to 16,384 bytes, so it runs on devices with 16 KB pages.

**In the background** a generation keeps running, but slowly, and it returns to full speed when the
app comes back, where it ran to its end. Android moves the app to a few slow cores, and the 4
threads wait for each other there. With SmolVLM the OnePlus 9 (LineageOS) fell from about 50 to 10
tokens per second in a minute away. The Pixel 4 fell from 35 to 0.2, with up to 10 seconds between
tokens, for the 13 minutes of the test. Neither system stopped or killed the app, but Android may
freeze a cached app, and may kill a large one early. Cancel when the app leaves the
screen, or expect to wait.

### Apple

llama.cpp `b13887`, January 2027, release builds with the frust scaffold's release profile, medians
of three runs. The iPhone is a 13 mini (iPhone14,4, A15, 4 GB, iOS 27.4) running an app made with
`frust create`, with 3 threads (the default, half of its processors). The Mac is an Apple M4 with 5
threads, and the Simulator is an iPhone 17 on iOS 27.2 on that Mac. "Metal" is every layer and the
projector on the GPU, "CPU" is `GpuLayers::None`.

`GpuLayers::Auto` is Metal on macOS and on iOS devices, and the CPU on the iOS Simulator. There
Metal starts (`Apple iOS simulator GPU`), but loading the projector traps in `newBufferWithLength`,
and the 260K story model produces 200 tokens of empty text.

| SmolVLM 500M Instruct, Q8_0 | iPhone, Metal | iPhone, CPU | macOS, Metal | macOS, CPU | Simulator, CPU |
|---|---|---|---|---|---|
| Image encode time | 0.84 s | 8.0 s | 0.25 s | 1.0 s | 1.1 s |
| Short question, one image: time to first token | 0.89 s | 7.1 s | 0.28 s | 1.1 s | 1.2 s |
| Gate prompt cold: time to first token | 4.3 s | 53.5 s | 1.2 s | 5.7 s | 5.4 s |
| Gate prompt cold: total | 5.9 s | 58.9 s | 1.7 s | 6.9 s | 6.8 s |
| Gate prompt cached: time to first token | 1.1 s | 12.9 s | 0.31 s | 1.8 s | 1.8 s |
| Gate prompt cached: total | 2.2 s | 16.6 s | 0.65 s | 2.6 s | 2.7 s |
| With a second image: time to first token | 1.1 s | 13.2 s | 0.32 s | 1.8 s | 1.9 s |
| With a second image: total | 2.2 s | 17.4 s | 0.67 s | 2.8 s | 3.0 s |
| Gate prompt: generation, tokens per second | 39 to 42 | 12 to 13 | 132 to 135 | 51 to 58 | 46 to 54 |
| Peak memory footprint of the app | 631 MiB | 652 MiB | 615 MiB | 957 MiB | 917 MiB |

| Qwen3.5 0.8B, Q4_0 | iPhone, Metal | iPhone, CPU | macOS, Metal | macOS, CPU | Simulator, CPU |
|---|---|---|---|---|---|
| Image encode time | 0.35 s | 4.8 s | 0.11 s | 0.50 s | 0.56 s |
| Short question, one image: time to first token | 0.88 s | 11.7 s | 0.26 s | 0.94 s | 0.93 s |
| Gate prompt cold: time to first token | 5.2 s | 89.5 s | 1.6 s | 5.7 s | 5.5 s |
| Gate prompt cold: total | 7.4 s | 94.0 s | 2.3 s | 6.6 s | 6.4 s |
| Gate prompt cached: time to first token | 0.96 s | 14.3 s | 0.29 s | 1.2 s | 1.2 s |
| Gate prompt cached: total | 3.2 s | 19.2 s | 1.0 s | 2.1 s | 2.1 s |
| With a second image: time to first token | 1.8 s | 26.6 s | 0.54 s | 2.2 s | 2.2 s |
| With a second image: total | 4.1 s | 31.5 s | 1.3 s | 3.1 s | 3.2 s |
| Gate prompt: generation, tokens per second | 33 to 34 | 16 to 17 | 103 | 85 to 87 | 82 to 83 |
| Peak memory footprint of the app | 539 MiB | 584 MiB | 566 MiB | 1,089 MiB | 983 MiB |

- The evaluated and reused token counts are those of the Linux table above.
- Greedy answers to the cold gate prompt are the same text in every column. Elsewhere a close pick
  can differ: to the request with two images, the CPU of the Mac and of the Simulator gives other
  numbers than Metal and the iPhone, and Qwen3.5's other replies vary by a few characters.
- The iPhone's CPU figures are slow and drift with heat (SmolVLM cold: 35.7 to 57.7 s). The iOS
  device build targets `apple-a7`, without dot product or 16-bit float arithmetic
  ([sys/README.md](sys/README.md)); a build for newer cores was not measured.
- The first load on the iPhone spent 16 s while Metal compiled ggml's shaders from source. Later
  loads of SmolVLM took about 1 s.
- The app was never killed for memory: at most 652 MiB of the 2,091 MiB iOS offered it. The
  footprint leaves out clean pages of mapped model files. The `increased-memory-limit` entitlement
  was not tried: no developer account was signed in.

Time from `cancel()` to `Cancelled`, median and maximum. The prompt is 2,001 tokens.

| SmolVLM 500M | During the prompt | During the image encoder | During the reply |
|---|---|---|---|
| iPhone, Metal | 141 ms, 264 ms | 13 ms, 19 ms | 4 ms, 12 ms |
| iPhone, CPU | 8 ms, 25 ms | 43 ms, 192 ms | 1 ms, 1 ms |
| macOS, Metal | 28 ms, 58 ms | 1 ms, 19 ms | 2 ms, 5 ms |
| macOS, CPU | 1 ms, 6 ms | 4 ms, 14 ms | under 1 ms |

All stay far below a second, so prompts are still evaluated 256 tokens at a time.

**In the background** iOS suspends an app soon after it leaves the screen, and the generation simply goes on
when the app returns: after 5 s in another app it ran to its end, twice, with nothing to recover. An
app that keeps running there, here with `beginBackgroundTask`, may not use the GPU. The request ends
with `Event::Error`, and llama.cpp logs:

```
ggml_metal_synchronize: error: command buffer 0 failed with status 5
error: Insufficient Permission (to submit GPU work from background) (00000006:kIOGPUCommandBufferCallbackErrorBackgroundExecutionNotPermitted)
ggml_metal_graph_compute: backend is in error state from a previous command buffer failure - recreate the backend to recover
```

The session stays broken after the app returns. Drop it and make a new one: the model does not need
to be loaded again. Both runs failed during the reply. A failure inside the image encoder was not
tried; the projector has its own Metal state, so that may need the model loaded again. Cancel before
the app leaves the screen.

## Tests

```
cargo test
cargo test -- --ignored
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The ignored tests download about 2.2 GB of models once; [tests/README.md](tests/README.md) lists
them. For the measurements above add `--release` before the `--`, and `--nocapture
--test-threads=1` after it.

## Licences

MIT OR Apache-2.0. An app that ships this crate also ships llama.cpp and ggml: carry [NOTICE](NOTICE).
