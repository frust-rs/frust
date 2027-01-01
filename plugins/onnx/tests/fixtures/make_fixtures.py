"""Regenerates the untrusted-mode fixtures (see README.md). Run by hand, never by a gate:

    python3 -m venv venv && venv/bin/pip install onnx
    venv/bin/python -I make_fixtures.py <output directory>
"""

import pathlib
import struct
import sys

import onnx
from onnx import SparseTensorProto, TensorProto, helper

FLOAT, INT64, BOOL = TensorProto.FLOAT, TensorProto.INT64, TensorProto.BOOL
OUT = pathlib.Path(sys.argv[1])


def value(name, dtype, shape):
    return helper.make_tensor_value_info(name, dtype, shape)


def int64(name, values):
    return helper.make_tensor(name, INT64, [len(values)], values)


def save(
    name,
    nodes,
    inputs,
    outputs,
    initializers=(),
    sparse_initializers=(),
    functions=(),
    domains=(),
    check=True,
):
    graph = helper.make_graph(
        nodes,
        name,
        inputs,
        outputs,
        initializer=list(initializers),
        sparse_initializer=list(sparse_initializers),
    )
    opsets = [helper.make_opsetid("", 13)] + [helper.make_opsetid(d, 1) for d in domains]
    model = helper.make_model(
        graph,
        producer_name="frust-onnx-fixtures",
        opset_imports=opsets,
        functions=list(functions),
    )
    model.ir_version = 8
    if check:
        onnx.checker.check_model(model)
    (OUT / f"{name}.onnx").write_bytes(model.SerializeToString(deterministic=True))


COUNT = 4096  # elements of external_data.bin, each 7.0
PLACEHOLDER = "@" * 255


def external(location, count=COUNT, name="w"):
    """`count` f32 values stored in the file `location`."""
    tensor = TensorProto(name=name, data_type=FLOAT, dims=[count])
    tensor.data_location = TensorProto.EXTERNAL
    for key, text in (("location", location), ("offset", "0"), ("length", str(4 * count))):
        tensor.external_data.add(key=key, value=text)
    return tensor


def joined(name, nodes=(), count=COUNT, **parts):
    """y = Concat(x, w), where `nodes` or an initializer in `parts` provide w."""
    save(
        name,
        [*nodes, helper.make_node("Concat", ["x", "w"], ["y"], axis=0)],
        [value("x", FLOAT, [3])],
        [value("y", FLOAT, [3 + count])],
        check=False,  # the checker wants the model's directory
        **parts,
    )


def external_data():
    """Models whose w is in external_data.bin: by path form, then by place in the model.

    The size matters: an optimizer pass fails on a small external initializer of a model loaded
    from memory, which would look like a refusal.
    """
    data = "external_data.bin"
    (OUT / data).write_bytes(struct.pack("<f", 7.0) * COUNT)
    joined("external_data", initializers=[external(data)])
    joined("external_data_small", count=3, initializers=[external(data, 3)])
    joined("external_data_parent", initializers=[external(f"../{data}")])
    # The test replaces the placeholder with a path of its own, padded to the same length.
    joined("external_data_template", initializers=[external(PLACEHOLDER)])

    constant = helper.make_node("Constant", [], ["w"], value=external(data))
    joined("external_data_constant", [constant])

    function = helper.make_function(
        "example.local", "Weights", [], ["w"], [constant], [helper.make_opsetid("", 13)]
    )
    call = helper.make_node("Weights", [], ["w"], domain="example.local")
    joined("external_data_function", [call], functions=[function], domains=["example.local"])

    def branch(name):
        return helper.make_graph(
            [helper.make_node("Identity", [f"{name}_w"], [f"{name}_out"])],
            name,
            [],
            [value(f"{name}_out", FLOAT, [COUNT])],
            initializer=[external(data, name=f"{name}_w")],
        )

    joined(
        "external_data_subgraph",
        [
            helper.make_node("Size", ["x"], ["size"]),
            helper.make_node("Cast", ["size"], ["any"], to=BOOL),
            helper.make_node(
                "If", ["any"], ["w"], then_branch=branch("then"), else_branch=branch("else")
            ),
        ],
    )

    sparse = SparseTensorProto(dims=[COUNT])
    sparse.values.CopyFrom(external(data))
    sparse.indices.CopyFrom(int64("indices", list(range(COUNT))))
    joined("external_data_sparse", sparse_initializers=[sparse])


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
