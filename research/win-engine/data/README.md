# Preparing the matches

`FORMAT.md` describes the output. Every converter checks `../sealed/sealed.py` first and refuses a sealed match.

```
pip install numpy polars pyarrow pandas scipy numba orjson awpy==3.7.0 demoparser2==0.42.2
python cs2.py DEMO OUT.npz --level pro --source owner/collection/path   # one CS2 demo (.dem, .dem.bz2 or a link)
python batch.py LIST OUT_DIR 5 ranked                                   # a list of Hugging Face paths
```

The thread that holds the sealed matches adds `--sealed` to `cs2.py`. Nobody else does.

## Sources and licences
| Data | Licence | What it means here |
| --- | --- | --- |
| ESTA (pro CS:GO) | CC BY-SA 4.0 | Credit it. Tables made from it must be shared under the same licence, so they stay out of this MIT repository. |
| `dkmgaming/cs2-demos` (Valve matches) | "other", no terms given | Unclear. Fine to study; ask the owner before shipping anything built on it. |
| `skkwowee/chimera-cs2` (pro) | MIT, set by the uploader | The uploader did not make the matches, so this may not cover them. |
| `cs2povarchive/cs2-demos` (pro) | Apache 2.0, set by the uploader | The same doubt. |
| `CS2CD` (ordinary players, already tables) | CC BY 4.0 | Credit it. The clearest CS2 licence of all. |
| `aldigobbler/cs2demos` (pro) | none stated | Not used. |
| Map files (walkable areas, geometry) | Valve's | Download them, do not add them here. |

Whether a model trained on data counts as a copy of it is not settled law. This is a reading of the licence labels, not legal advice.

Ranked matches are stored without names or Steam ids. Pro players appear as a hash of their public id.
