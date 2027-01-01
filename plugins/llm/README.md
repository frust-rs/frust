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
git submodule update --init --depth 1 plugins/llm/sys/llama.cpp   # from the repository root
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

## Platform status

| Platform | Status |
|---|---|
| Linux x86_64, CPU | Measured, see below |
| Android arm64-v8a | Pending |
| iOS arm64, Metal | Pending |

Desktop row: Intel Core i5-12600, 94 GB RAM, Linux 6.18, llama.cpp `b13887`, 6 threads, release build,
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
