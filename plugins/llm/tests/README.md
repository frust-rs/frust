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

`ggml-org/models` redirects to `ggml-org/models-moved`.

`fixtures/tool_calls.schema.json` is the tool-call schema, and `fixtures/tool_calls.gbnf` is the same
shape written by hand. The offline tests use the vocabulary files in `sys/llama.cpp/models`.
