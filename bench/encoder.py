"""Local, text-only ONNX inference for okctx. No network or model downloads."""
from pathlib import Path
import json, sys, time
import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

class Encoder:
    def __init__(self, base, name):
        self.gemma = name == "gemma"
        path = Path(base) / name
        opts = ort.SessionOptions()
        opts.intra_op_num_threads = 4
        opts.inter_op_num_threads = 1
        opts.add_session_config_entry("session.intra_op.allow_spinning", "0")
        self.tok = Tokenizer.from_file(str(path / "tokenizer.json"))
        self.tok.enable_truncation(max_length=256)
        self.session = ort.InferenceSession(str(path / "model_quantized.onnx"), opts, providers=["CPUExecutionProvider"])
        self.inputs = [x.name for x in self.session.get_inputs()]

    def encode(self, text, title=None):
        if title is None:
            text = ("task: search result | query: " if self.gemma else
                    "Instruct: Given a web search query, retrieve relevant passages that answer the query\nQuery:") + text
        else:
            text = f"title: {title} | text: {text}" if self.gemma else f"{title}\n{text}"
        ids = np.array([self.tok.encode(text).ids], dtype=np.int64)
        args = {"input_ids": ids, "attention_mask": np.ones_like(ids),
                "position_ids": np.arange(ids.shape[1], dtype=np.int64)[None,:],
                "token_type_ids": np.zeros_like(ids)}
        for k in self.inputs:
            if k.endswith("_features"):
                args[k] = np.empty((0,512),np.float32)
            elif k.startswith("past_key_values."):
                args[k] = np.empty((1,8,0,128),np.float32)
        y = self.session.run(["sentence_embedding" if self.gemma else "last_hidden_state"], {k: args[k] for k in self.inputs})[0][0]
        if y.ndim == 2:
            y = y.mean(axis=0) if self.gemma else y[-1]
        norm = np.linalg.norm(y)
        if not np.isfinite(norm) or norm == 0:
            raise ValueError("bad embedding")
        return y / norm

if __name__ == "__main__":
    enc = Encoder(*sys.argv[1:3])
    batch = json.load(sys.stdin)
    json.dump([enc.encode(*item).tolist() for item in batch], sys.stdout)
