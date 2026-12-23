"""Convertit le réseau « person-reidentification-retail-0288 » d'Intel, du format OpenVINO à ONNX.
Usage : python convertir.py modele.xml modele.bin empreinte.onnx (il faut les modules onnx et numpy)."""
import sys
import xml.etree.ElementTree as ET
import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

KIND = {"f32": np.float32, "f16": np.float16, "i64": np.int64, "i32": np.int32, "u8": np.uint8}
net = ET.parse(sys.argv[1]).getroot()
weights = open(sys.argv[2], "rb").read()
layers = {l.get("id"): l for l in net.find("layers")}
source = {(e.get("to-layer"), e.get("to-port")): (e.get("from-layer"), e.get("from-port")) for e in net.find("edges")}
ports = lambda l, side: [p.get("id") for p in l.find(side)] if l.find(side) is not None else []
shape = lambda l: [int(d.text) for d in l.find("output")[0].findall("dim")]
ints = lambda s: [int(x) for x in s.split(",")]
const, name, nodes, inits = {}, {}, [], []

def tensor(value):
    n = f"w{len(inits)}"
    inits.append(numpy_helper.from_array(np.ascontiguousarray(value), n))
    return n

def emit(op, inputs, l, **attributes):
    out = f"t{len(nodes)}"
    nodes.append(helper.make_node(op, inputs, [out], **attributes))
    name[l.get("id")] = out

for i, l in layers.items():
    kind, d = l.get("type"), (l.find("data").attrib if l.find("data") is not None else {})
    src = [source[(i, p)][0] for p in ports(l, "input")]
    get = lambda k: name[src[k]] if src[k] in name else tensor(const[src[k]])
    if kind == "Parameter":
        name[i], size = "image", shape(l)
    elif kind == "Const":
        dims = ints(d["shape"]) if d["shape"] else []
        o, n = int(d["offset"]), int(d["size"])
        value = np.frombuffer(weights[o:o + n], KIND[d["element_type"]]).reshape(dims)
        const[i] = value.astype(np.float32) if value.dtype == np.float16 else value
    elif kind in ("Add", "Multiply", "Subtract"):
        emit({"Add": "Add", "Multiply": "Mul", "Subtract": "Sub"}[kind], [get(0), get(1)], l)
    elif kind in ("Convolution", "GroupConvolution"):
        w, group = const[src[1]], 1
        if kind == "GroupConvolution":
            group = w.shape[0]
            w = w.reshape(w.shape[0] * w.shape[1], *w.shape[2:])
        emit("Conv", [get(0), tensor(w)], l, group=group, kernel_shape=list(w.shape[2:]), strides=ints(d["strides"]),
             dilations=ints(d["dilations"]), pads=ints(d["pads_begin"]) + ints(d["pads_end"]))
    elif kind in ("MaxPool", "AvgPool"):
        emit("MaxPool" if kind == "MaxPool" else "AveragePool", [get(0)], l, kernel_shape=ints(d["kernel"]),
             strides=ints(d["strides"]), pads=ints(d["pads_begin"]) + ints(d["pads_end"]))
    elif kind in ("ReLU", "Sigmoid"):
        emit("Relu" if kind == "ReLU" else "Sigmoid", [get(0)], l)
    elif kind == "ReduceMean":
        emit("ReduceMean", [get(0)], l, axes=[int(a) for a in const[src[1]].ravel()], keepdims=int(d["keep_dims"] == "true"))
    elif kind == "MVN":
        n = shape(l)[1]
        emit("InstanceNormalization", [get(0), tensor(np.ones(n, np.float32)), tensor(np.zeros(n, np.float32))], l, epsilon=float(d["eps"]))
    elif kind == "PReLU":
        emit("PRelu", [get(0), get(1)], l)
    elif kind == "Reshape":  # tailles connues : inutile de les recalculer
        emit("Reshape", [get(0), tensor(np.array(shape(l), np.int64))], l)
    elif kind == "MatMul":
        w = const[src[1]]
        emit("MatMul", [get(0), tensor(w.T if d["transpose_b"] == "true" else w)], l)
    elif kind == "Gather" and src[0] in name:  # ordre des couleurs
        emit("Gather", [get(0), tensor(const[src[1]].astype(np.int64))], l, axis=int(const[src[2]].ravel()[0]))
    elif kind == "Result":
        last, dims = name[src[0]], [int(x.text) for x in l.find("input")[0].findall("dim")]
    elif kind not in ("ShapeOf", "Gather", "Concat"):
        sys.exit(f"opération inconnue : {kind}")

for node in nodes:
    node.output[:] = ["empreinte" if n == last else n for n in node.output]
info = lambda n, s: helper.make_tensor_value_info(n, TensorProto.FLOAT, s)
used = {n for node in nodes for n in node.input}
graph = helper.make_graph(nodes, "reid", [info("image", size)], [info("empreinte", dims)], [t for t in inits if t.name in used])
model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 13)], ir_version=8)
onnx.checker.check_model(model, full_check=True)
onnx.save(model, sys.argv[3])
print(sys.argv[3], len(nodes), "opérations,", sum(numpy_helper.to_array(t).size for t in graph.initializer), "nombres")
