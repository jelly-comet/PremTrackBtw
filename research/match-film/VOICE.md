# The coach's voice: what it is and what we may do with it

Checked at the source on 30 December 2026. The choice: **Phonon 31m English by Gradium, speaking as "Russell"**.

| Part | Licence | Free and paid use | Where it says so |
| --- | --- | --- | --- |
| Code: `ptts` 0.10.2, `xn` 0.2.16 | MIT or Apache-2.0 | yes | [repository](https://github.com/gradium-ai/xn-ptts#license), [xn](https://github.com/LaurentMazare/xn) |
| Weights and tokenizer: `phonon-31m-en`, revision `a924866d`, 22 Dec 2026 | Apache-2.0 | yes: the card says it "allows commercial use" | [model card](https://huggingface.co/gradium/phonon-31m-en#license), `LICENSE` beside the weights |
| Voice: Russell, `_6Aslh2DxfmnRLmP`, in `phonon-voices`, revision `48cc4f31` | Apache-2.0 | yes | [header of the voices' card](https://huggingface.co/gradium/phonon-voices); the repository has no licence file of its own |

Only the 31m English model is free this way. Phonon 40m, 13m, 6.8m and 4.5m are CC BY-NC: never switch to them.

## Whose voice is it?
Nobody's. Gradium's post [New voices: how we pick the one that wins](https://gradium.ai/blog/how-new-voices-are-chosen) (4 August 2026) shows this very voice, by its ID, and says of the voices in it: "generated with Gradium's voice design model from a text prompt, not recorded with an actor".

This is why the film has one coach. Harper and Alfie of the same catalogue were tried too, but no page found names them as generated, so they are left out.

## What stays open
- Gradium doesn't say what recordings the model itself learned from. Kokoro and most others don't fully either.
- It is the maker's word; nobody outside has checked it.
- The model card asks not to pretend to be a real person, and to tell listeners that the speech is synthetic where that matters to them. The app should say so next to the film. Sites such as TikTok have their own rules on labelling: to be read before the app suggests posting there.

## The others
| | Licence | Why not |
| --- | --- | --- |
| [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) | Apache-2.0 | The second choice. Its card says part of its training was speech made by closed commercial models, so where its voices come from is less clear. It needs a pronunciation step, whose usual fallback, espeak-ng, is GPL |
| Supertonic | weights under OpenRAIL-M | Comes with rules of use that we would have to pass on |
