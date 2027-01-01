# Test fixtures

## `add_f32.onnx`

A 123-byte model: two f32 inputs `a` and `b`, both of shape `[1, 3]`, and one output
`sum = a + b` (a single `Add` node). Opset 13 (default domain), IR version 8, producer name
`frust-onnx-fixtures`. SHA-256 `46e92a6c454d9b8a5b4195480d72d4190eb07e27caf06201e5a9057d616555cc`.

Generated with Python 3.14.7 and the `onnx` package 1.23.2 (pulling protobuf 7.36.2, numpy 2.5.5,
ml_dtypes 0.7.0 and typing_extensions 4.16.0), installed in a throwaway virtualenv, never the
system Python:

```sh
python3 -m venv venv
venv/bin/pip install onnx
venv/bin/python -I make_add_f32.py add_f32.onnx
```

`make_add_f32.py`:

```python
import sys

import onnx
from onnx import TensorProto, helper

a = helper.make_tensor_value_info("a", TensorProto.FLOAT, [1, 3])
b = helper.make_tensor_value_info("b", TensorProto.FLOAT, [1, 3])
total = helper.make_tensor_value_info("sum", TensorProto.FLOAT, [1, 3])
node = helper.make_node("Add", ["a", "b"], ["sum"])
graph = helper.make_graph([node], "add_f32", [a, b], [total])
model = helper.make_model(
    graph,
    producer_name="frust-onnx-fixtures",
    opset_imports=[helper.make_opsetid("", 13)],
)
model.ir_version = 8
onnx.checker.check_model(model, full_check=True)
onnx.save(model, sys.argv[1])
```

The output is byte-for-byte reproducible with these versions. IR version 8 and opset 13 are set
explicitly, rather than taking the `onnx` package's newest defaults, so the model also loads on
ONNX Runtime releases older than the pinned one.

## The untrusted-mode fixtures

Used by `tests/untrusted.rs`. Opset 13, IR version 8, producer name `frust-onnx-fixtures`.

| File | Bytes | Contents | SHA-256 |
|------|-------|----------|---------|
| `external_data.onnx` | 187 | `y = Concat(x, w)`: `x` is `[3]`, `w` is 4096 f32 stored outside the model, in `external_data.bin` | `51e09cc63a25b3bd1b8c5c864df51ca6071d29c32a9f825e515610e5b89f8995` |
| `external_data.bin` | 16384 | the weights of `external_data.onnx`: 4096 times 7.0 | `25e86f59d1a19a67b46da05aab1827c5694d8ca35135fb3381473cc555c04f5b` |
| `external_data_small.onnx` | 188 | the same with `w` the first 3 values of `external_data.bin` | `9dfb5c80c2ff04a12cdf5d3a2b4a7fd69dda5364328ce481cb177e0ea3ac8513` |
| `external_data_parent.onnx` | 197 | `external_data.onnx` with the location `../external_data.bin` | `e9715c8e24107613aa4cb69cd6006a3e6d212e60e7e082378b348b96bf470225` |
| `external_data_template.onnx` | 437 | `external_data.onnx` with 255 times `@` as the location; the test puts a path of its own there | `583e9bbedc60268029a29c6e351910f1b67fa97feff00a810694a6c839a454a5` |
| `external_data_constant.onnx` | 223 | the same model with the reference in a `Constant` node's attribute | `fab9934357d8120ed03fc9a5cf82ab9a4ab5c9d2511d1a5f25609ff383ac05b8` |
| `external_data_function.onnx` | 307 | the same model with the reference in a `Constant` node of a model-local function | `e951028416de8746482dce85f4805afb42e08188d9b0b3ab58a7379a1d709061` |
| `external_data_subgraph.onnx` | 507 | the same model with the reference in an initializer of each branch of an `If` | `ac757fba78a883f80102abeb0fef20b19bc327d633042a89948b4e708c36be37` |
| `external_data_sparse.onnx` | 8284 | the same model with the reference in the values of a sparse initializer | `142ed2927d0338f6c4b749792ea0588fd46ccdbebffd585e5e2909adcac9305a` |
| `unknown_operator.onnx` | 138 | one `Mystery` node from the domain `example.unknown` | `6a06d53b4a86f8c589c1d8cb547ae2148e6afe9141f07e4922413a6944c7bc7b` |
| `slow_loop.onnx` | 287 | a `Loop` of `trips` (i64 scalar input) iterations, each adding `x` (`[1]`) to the result: a run takes as long as `trips` says, with node boundaries throughout | `b0e485916ffed61405e4b6f97421c7d6b6d8976b1678cbf592f26820c469380a` |
| `huge_static_input.onnx` | 122 | `y = ReduceMax(x)`, `x` a static `[1024, 1024]` f32 input (4 MiB) | `1dd2fb9f5ec3ae3088e91c0a8d7ab0b1b9377134a4ba01eb2a49467e44eaa49a` |
| `overflowing_static_input.onnx` | 135 | the same with `x` of `[2^62, 4]`, whose byte size overflows 64 bits | `c6eb5992d635c87b33d4c17a292d863a5804f75e35921404216d1e020685e6d0` |
| `huge_static_output.onnx` | 133 | `y = Expand(x)` to a static `[1024, 1024]` f32 output (4 MiB) | `aff077f921faec4a28efec91a2971b75fa9d3920a50bd1d670430237171883a5` |
| `dynamic_input.onnx` | 95 | `y = -x`, both of shape `[?]` | `a683923c2012cdd47f8075e90696e80f01b59c588e51704d6cc39b2e3972310f` |
| `dynamic_output.onnx` | 126 | `y = Expand(x, shape)`, `shape` an input: an output of shape `[?]` | `e0f1218f58346c9afd73443c00423ae6b352557da938e47b140d6ad629a69288` |

`external_data.onnx` keeps its weights large on purpose. An ONNX Runtime 1.31.0 optimizer pass fails
on a small external initializer of a model loaded from memory, which looks like a refusal to read
the file and is not one. `external_data_small.onnx` is that case: the tests of it look for the
runtime's message about the folder, not for just any failure.

An absolute path cannot be in a fixture, because it must name a file that exists on the machine the
test runs on. `external_data_template.onnx` has a placeholder of a fixed length instead, since the
length of the location is part of the file format; the test overwrites it with the path, its first
`/` repeated to fill the space.

Generated by `make_fixtures.py` with Python 3.14.10 and the `onnx` package 1.24.0 (protobuf 7.37.1,
numpy 2.6.0, ml_dtypes 0.7.0), in a throwaway virtualenv as above; no gate runs it:

```sh
venv/bin/python -I make_fixtures.py .
```
