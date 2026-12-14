# How b17's chat finds a file's passages, and its reranker (2026-12-04)

Read from the bundled Open WebUI (`/Applications/Earendel.app/Contents/Resources/open-webui/site-packages/open_webui`)
and a read-only copy of the person's `webui.db` (`config` table). No model was run.

## The person's Documents settings (View › Admin › Documents)

| key | value |
|---|---|
| `rag.enable_hybrid_search` | false |
| `rag.hybrid_bm25_weight` | 0.5 |
| `rag.top_k` / `rag.top_k_reranker` | 3 / 3 |
| `rag.relevance_threshold` | 0 |
| `rag.chunk_size` / `rag.chunk_overlap` | 1000 / 100 |
| `rag.reranking_engine` / `rag.reranking_model` / `rag.external_reranker_url` | "" / "" / "" |
| `rag.embedding_engine` / `rag.embedding_model` | ollama / qwen3-embedding:4b |
| `task.query.retrieval.enable` | false (the question itself is the query) |

## What b17 does with them (`retrieval/utils.py`)

- Each file item is its own query (`get_sources_from_items` → `query_collection` per item), `k = top_k`.
- Hybrid off: `query_doc`, Chroma with `hnsw:space: cosine`: the `top_k` chunks nearest by meaning.
  No threshold.
- Hybrid on (`query_doc_with_hybrid_search`, Chroma has no native hybrid): BM25Okapi top `k` and
  vector top `k`; weight ≤ 0 vector alone, ≥ 1 BM25 alone, else both (`EnsembleRetriever`, weighted
  RRF, not cut). Then `RerankCompressor`: with no reranker it scores every candidate again by
  cosine with the question's embedding, drops those under `relevance_threshold` (when it is not 0),
  sorts, keeps `top_k_reranker`, then `min(top_k, top_k_reranker)`. So the RRF order and the weight
  between 0 and 1 do not decide the final order: cosine does.
- Embedding request: `POST /api/embed {"input", "model", "truncate": true}`, no `keep_alive`, no
  query or content prefix (`RAG_EMBEDDING_QUERY_PREFIX` unset).

## The reranker

- The field: `Documents.svelte` shows Reranking Engine and Reranking Model only inside
  `{#if RAGConfig.ENABLE_RAG_HYBRID_SEARCH === true}` (source map of `nodes/2.C6bysASO.js`). The person
  has hybrid off, so the field is hidden today.
- Local model (engine ""): `get_rf` builds a sentence-transformers `CrossEncoder(get_model_path(model))`.
  Earendel starts Open WebUI with `OFFLINE_MODE=true` and `SENTENCE_TRANSFORMERS_HOME` /
  `HF_HOME = <support>/open-webui/cache/embedding/models` (`chat_server.rs`). `OFFLINE_MODE` forces
  `local_files_only=True` and makes `get_model_path` re-raise. That folder does not exist on this Mac
  (`ls` → No such file or directory), and nothing in the bundle fills it. Reproduced with the bundled
  Python and `huggingface_hub.snapshot_download(local_files_only=True)` on an empty cache:
  `LocalEntryNotFoundError` for `BAAI/bge-reranker-v2-m3` and `cross-encoder/ms-marco-MiniLM-L-6-v2`.
- Saving one (`routers/retrieval.py`, update config): the load error is logged and
  `config.ENABLE_RAG_HYBRID_SEARCH = False` — hybrid is switched off. So a local reranker
  never works in b17: choosing one turns hybrid search off.
- External engine: `ExternalReranker` posts `{model, query, documents, top_n}` to a URL the person
  types. It works only with a rerank server the person runs; Earendel ships none (its engine has no
  rerank endpoint; nothing in `host/` serves one). Unused by the person (URL "").

Conclusion: local reranker — cannot work in b17, no parity to keep. External reranker — unused and
not provided by Earendel; cost to carry it: one HTTP POST in `documents::retrieve` in place of the
cosine score when `rag.reranking_engine = "external"` (about 60 lines and a fake-endpoint test, no
model in the engine). Not built in 1.44.0; on the coordinator's list.
