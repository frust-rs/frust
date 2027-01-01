# Test models

`cargo test -- --ignored` downloads these files with `curl` into `tmp/models` in the cargo target
directory, checks their SHA-256, and keeps them. Files above 100 MB are limited to 2 MB/s. To fetch
one yourself, save it there under the name below.

None is gated, and none is redistributed with this crate. `common/mod.rs` holds the exact revisions
and hashes.

| Saved as | Source on huggingface.co | Size in bytes | Licence | Used for |
|---|---|---|---|---|
| `stories260K.gguf` | `ggml-org/models-moved`, `tinyllamas/stories260K.gguf` | 1,185,376 | the repository states none; the original, `karpathy/tinyllamas`, is MIT | generation, cancel, stop strings, prefix reuse |
| `qwen2.5-0.5b-instruct-q4_k_m.gguf` | `Qwen/Qwen2.5-0.5B-Instruct-GGUF` | 491,400,032 | Apache-2.0 | constrained output, cancel during a prompt, speed |
| `bge-small-en-v1.5-f16.gguf` | `ggml-org/models-moved`, `bert-bge-small/ggml-model-f16.gguf` | 67,308,128 | the repository states none; the original, `BAAI/bge-small-en-v1.5`, is MIT | embeddings |
| `embeddinggemma-300M-Q8_0.gguf` | `ggml-org/embeddinggemma-300M-GGUF` | 333,590,944 | the repository states none; the original, `google/embeddinggemma-300M`, is under the Gemma terms of use | embeddings |
| `SmolVLM-500M-Instruct-Q8_0.gguf` | `ggml-org/SmolVLM-500M-Instruct-GGUF` | 436,806,912 | Apache-2.0 | image input, the gate prompt |
| `mmproj-SmolVLM-500M-Instruct-Q8_0.gguf` | the same | 108,783,360 | Apache-2.0 | its projector |
| `Qwen3.5-0.8B-Q4_0.gguf` | `ggml-org/Qwen3.5-0.8B-GGUF` | 563,036,064 | Apache-2.0 | image input in the Qwen3.5 family, the gate prompt |
| `mmproj-Qwen3.5-0.8B-Q8_0.gguf` | the same | 115,923,616 | Apache-2.0 | its projector |
| `stories15M_MOE-F16.gguf` | `ggml-org/stories15M_MOE` | 73,466,432 | MIT | the base model of the adapter |
| `moe_shakespeare15M.gguf` | the same | 16,364,896 | MIT | a LoRA adapter |

`ggml-org/models` redirects to `ggml-org/models-moved`.

`fixtures/tool_calls.schema.json` is the tool-call schema, and `fixtures/tool_calls.gbnf` is the same
shape written by hand. The offline tests use the vocabulary files in `sys/llama.cpp/models`.

# The gate prompt

`support/gate.rs` builds the one request shape that every platform times, so their numbers compare.
In order:

1. a fixed instruction and a tool list generated from the schema fixture, about 2,900 tokens;
2. one picture of 512 by 512 pixels, drawn by `support/images.rs`;
3. a line of measurements;
4. a short request.

The reply is exactly two tool calls, limited to 100 tokens, and greedy. Part 1 never changes, so it is
what a session reuses. Run these in one session with a context of `gate::CONTEXT_TOKENS`:

| Request | What it times |
|---|---|
| `gate::request(gate::first())` | cold |
| `gate::request(gate::second())` | the case that matters: other image, numbers and request behind the cached part 1 |
| `gate::request(gate::second_with_two_images())` | the last request with one more image |

`vision.rs` does that in `run_gate`, and checks that a fresh session gives the same answer as the
cached one. Both files need only `frust_llm` and `serde_json`. Another program can include them by
path, side by side in one module:

```rust,ignore
mod support {
    #[path = "/path/to/plugins/llm/tests/support/images.rs"]
    pub mod images;
    #[path = "/path/to/plugins/llm/tests/support/gate.rs"]
    pub mod gate;
}
```

On a phone, include both files that way in an app, build it in release mode, and keep the screen on.
A release app cannot open a file in shared storage, but it can read one that is readable by all in
`/data/local/tmp`, and copy it into its own files directory:

```
adb push model.gguf /data/local/tmp/
adb shell chmod 644 /data/local/tmp/model.gguf
```
