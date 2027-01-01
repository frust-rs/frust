"""Regenerates the untrusted-mode fixtures (see README.md). Run by hand, never by a gate:

    python3 -m venv venv && venv/bin/pip install onnx
    venv/bin/python -I make_fixtures.py <output directory>
"""

import pathlib
import struct
import sys

import onnx
from onnx import TensorProto, helper

FLOAT, INT64, BOOL = TensorProto.FLOAT, TensorProto.INT64, TensorProto.BOOL
OUT = pathlib.Path(sys.argv[1])


def value(name, dtype, shape):
    return helper.make_tensor_value_info(name, dtype, shape)


def int64(name, values):
    return helper.make_tensor(name, INT64, [len(values)], values)


def save(name, nodes, inputs, outputs, initializers=(), domains=(), check=True):
    graph = helper.make_graph(nodes, name, inputs, outputs, initializer=list(initializers))
    opsets = [helper.make_opsetid("", 13)] + [helper.make_opsetid(d, 1) for d in domains]
    model = helper.make_model(graph, producer_name="frust-onnx-fixtures", opset_imports=opsets)
    model.ir_version = 8
    if check:
        onnx.checker.check_model(model)
    (OUT / f"{name}.onnx").write_bytes(model.SerializeToString(deterministic=True))


def external_data():
    """Concatenates x and w, where w is 4096 times 7.0, stored in the sibling external_data.bin.

    The size matters: an optimizer pass fails on a small external initializer of a model loaded
    from memory, which would look like a refusal.
    """
    count = 4096
    weights = TensorProto(name="w", data_type=FLOAT, dims=[count])
    weights.data_location = TensorProto.EXTERNAL
    for key, text in (("location", "external_data.bin"), ("offset", "0"), ("length", str(4 * count))):
        weights.external_data.add(key=key, value=text)
    (OUT / "external_data.bin").write_bytes(struct.pack("<f", 7.0) * count)
    save(
        "external_data",
        [helper.make_node("Concat", ["x", "w"], ["y"], axis=0)],
        [value("x", FLOAT, [3])],
        [value("y", FLOAT, [3 + count])],
        [weights],
        check=False,  # the checker wants the model's directory
    )


def unknown_operator():
    """One node of the operator `Mystery`, from a domain no runtime knows."""
    save(
        "unknown_operator",
        [helper.make_node("Mystery", ["x"], ["y"], domain="example.unknown")],
        [value("x", FLOAT, [3])],
        [value("y", FLOAT, [3])],
        domains=["example.unknown"],
    )


def slow_loop():
    """Adds `x` to an accumulator in a Loop of `trips` iterations, two nodes each."""
    body = helper.make_graph(
        [
            helper.make_node("Identity", ["going"], ["still_going"]),
            helper.make_node("Add", ["acc", "x"], ["next"]),
        ],
        "body",
        [value("step", INT64, []), value("going", BOOL, []), value("acc", FLOAT, [1])],
        [value("still_going", BOOL, []), value("next", FLOAT, [1])],
    )
    save(
        "slow_loop",
        [helper.make_node("Loop", ["trips", "", "x"], ["y"], body=body)],
        [value("x", FLOAT, [1]), value("trips", INT64, [])],
        [value("y", FLOAT, [1])],
    )


def reduced(name, shape):
    """A static input of `shape`, reduced to one element."""
    save(
        name,
        [helper.make_node("ReduceMax", ["x"], ["y"], keepdims=0)],
        [value("x", FLOAT, shape)],
        [value("y", FLOAT, [])],
    )


def huge_static_output():
    """Expands a [1] input to a static [1024, 1024] output (4 MiB)."""
    save(
        "huge_static_output",
        [helper.make_node("Expand", ["x", "shape"], ["y"])],
        [value("x", FLOAT, [1])],
        [value("y", FLOAT, [1024, 1024])],
        [int64("shape", [1024, 1024])],
    )


def dynamic_output():
    """Expands a [1] input to the shape given by the input `shape`: [?] elements."""
    save(
        "dynamic_output",
        [helper.make_node("Expand", ["x", "shape"], ["y"])],
        [value("x", FLOAT, [1]), value("shape", INT64, [1])],
        [value("y", FLOAT, ["n"])],
    )


def dynamic_input():
    """y = -x, both of shape [?]."""
    save(
        "dynamic_input",
        [helper.make_node("Neg", ["x"], ["y"])],
        [value("x", FLOAT, ["n"])],
        [value("y", FLOAT, ["n"])],
    )


external_data()
unknown_operator()
slow_loop()
reduced("huge_static_input", [1024, 1024])  # 4 MiB
reduced("overflowing_static_input", [2**62, 4])  # 2^66 bytes
huge_static_output()
dynamic_output()
dynamic_input()
