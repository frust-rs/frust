# frust-llm

On-device language models for Frust apps, over [llama.cpp](https://github.com/ggml-org/llama.cpp):
streamed text, JSON constrained by a schema, reuse of an evaluated prompt prefix, and cancel.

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

Reuse is exact. But a different reused prefix splits a prompt into other batches, and their rounding
can change a close pick, even in greedy mode.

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

## Tests

```
cargo test
cargo test -- --ignored
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The ignored tests download about 900 MB of models once; [tests/README.md](tests/README.md) lists
them. For the measurements above add `--release` before the `--`, and `--nocapture` after it.

## Licences

MIT OR Apache-2.0. An app that ships this crate also ships llama.cpp and ggml: carry [NOTICE](NOTICE).
