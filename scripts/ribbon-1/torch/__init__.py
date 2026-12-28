"""Reads a PyTorch checkpoint's tensors for transcribe.cpp's converter.

Stands in for torch, which would run any code in the checkpoint's pickle and is
a download of gigabytes. Anything but plain tensors is refused.
"""

import collections
import pickle
import zipfile

import numpy as np

float32 = "float32"

DTYPES = {
    "FloatStorage": np.dtype("float32"),
    "HalfStorage": np.dtype("float16"),
    "IntStorage": np.dtype("int32"),
    "LongStorage": np.dtype("int64"),
    "BoolStorage": np.dtype("bool"),
}


class Tensor:
    def __init__(self, array):
        self.array = array

    @property
    def dtype(self):
        return self.array.dtype.name

    @property
    def shape(self):
        return self.array.shape

    def detach(self):
        return self

    def cpu(self):
        return self

    def numpy(self):
        return self.array

    def __add__(self, other):
        return Tensor(self.array + other.array)


def rebuild_tensor(storage, offset, size, stride, *_):
    strides = [step * storage.itemsize for step in stride]
    return Tensor(np.lib.stride_tricks.as_strided(storage[offset:], size, strides))


def load(file, **_):
    archive = zipfile.ZipFile(file)
    index = next(name for name in archive.namelist() if name.endswith("/data.pkl"))
    root = index.removesuffix("data.pkl")
    storages = {}

    class Unpickler(pickle.Unpickler):
        def find_class(self, module, name):
            if (module, name) == ("collections", "OrderedDict"):
                return collections.OrderedDict
            if (module, name) == ("torch._utils", "_rebuild_tensor_v2"):
                return rebuild_tensor
            if module == "torch" and name in DTYPES:
                return DTYPES[name]
            raise pickle.UnpicklingError(f"{module}.{name} is not a plain tensor")

        def persistent_load(self, saved):
            _, dtype, key, *_ = saved
            if key not in storages:
                data = archive.read(f"{root}data/{key}")
                storages[key] = np.frombuffer(data, dtype)
            return storages[key]

    return Unpickler(archive.open(index)).load()
