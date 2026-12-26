# Offline interpretation checks

## Design

- One listener-preferred edit D and one preselected baseline A of the same two local recordings. No randomized population, no training or inference from a rating.
- Each excerpt has 745,500 stereo frames at 44,100 Hz (16.905 s). Both are gain-matched to -14.4 LUFS. D was attenuated 1 dB and A 0.1 dB.
- D's bass entrance and A's planned bass marker lie 8.905 s into the excerpt. A's overlap runs from 6.985 to 12.130 s. The source timestamps differ, so any semantic contrast mixes arrangement and transition effects.
- All runs used local files without opening an audio device. The prompts did not contain user ratings. No recording was uploaded and no model was added to the application.

## NVIDIA Music Flamingo

[NVIDIA model card](https://huggingface.co/nvidia/music-flamingo-2601-hf) · pinned revision 6b5be086d52f65a1e204cb0faf70bf54e2741ecd. Research use only. The 16,534,531,504-byte safetensors checkpoint matched the published SHA-256. The text transformer's 196 linear layers were loaded sequentially with bitsandbytes NF4 and nested statistics. Audio encoder, projection, text embedding and output head used BF16. CUDA allocation was capped at 10.75 GiB.

The local environment used Python 3.12.15, [PyTorch 2.10.0+cu128](https://pytorch.org/get-started/previous-versions/), [Transformers 5.27.1](https://huggingface.co/docs/transformers/model_doc/musicflamingo), Accelerate 1.16.0 and [bitsandbytes 0.51.0](https://huggingface.co/docs/bitsandbytes/installation). The checks required compute capability 12.0, an sm_120 build, an offline processor, batch size one and a single CPU thread. Device-wide numbers include other desktop users of the GPU. They exceed the PyTorch-only allocation.

Each generation used a separate context and the same neutral question. A 16 kHz mono derivative supplied 423 audio tokens per item. The 235-token budget truncated the second answer.

| Excerpt | Reported main change | Generation | Peak GPU used across desktop | Free host RAM minimum | GPU maximum |
| --- | ---: | ---: | ---: | ---: | ---: |
| D | 8.00 s | 21.92 s | 8,837 MiB | 19.3 GiB | 60 °C |
| A | 16.00 s | 23.41 s | 8,884 MiB | 19.5 GiB | 60 °C |

D elicited a description of a sparse vocal pickup into stronger kick and bass, with no competing leads. The timestamp was early by 905 ms. The tonal and four-on-the-floor claims were not validated. A's reported change fell 3.87 s beyond the end of the actual overlap. The answer even supplied an empty time range as its preceding section. These observations do not support automatic scoring, cue placement or vetoes.

D's structured JSON was safely written before a console encoding exception on a nonbreaking hyphen. The log writer was switched to UTF-8 before running A. Both answers and resource traces are preserved in the isolated research folder.

## Earshot

[Leonxlnx/earshot](https://github.com/Leonxlnx/earshot/tree/613c86743cc912c1dbbbf7a8c54ac472184b5b05) at revision 613c867. Only the Python sources and vocabulary metadata were needed. No sound bank, external audio, Gemini or online analysis. Used its pinned safetensors CLAP 16c8cc3 and AudioSet AST f826b80. Torch 2.10.0+cpu, Transformers 4.57.6, one thread per library, one audio window per forward pass, FP32 computation. Inputs are the same gain-matched stereo WAVs. The three CLAP windows start at 0, 5 and 6.905 s. Each contains the transfer.

| English query subject | D z | A z |
| --- | ---: | ---: |
| Smooth continuous transition | -1.77 | -0.71 |
| Abrupt broken beat | 0.04 | 0.29 |
| One kick at a time | -0.13 | -0.09 |
| Conflicting double kicks | -0.66 | -0.36 |
| Clear bass | 1.12 | 0.40 |
| Muddy overlapping bass | 0.77 | 1.47 |
| Clear solo voice | 1.09 | 1.23 |
| Clashing voices | 0.47 | 0.32 |

Earshot's ab chose A as the relatively closer sound to a smooth transition (difference 1.06, pair cosine 0.806). The file scores were stable under reversal. All 16 rank values failed the tool's own match threshold of 2.0. In particular A scored higher for both smooth and abrupt descriptions. Clear vs muddy bass pointed toward D. AudioSet gave Music 0.76 vs 0.70. Whole-clip onsets per second were 5.3 vs 5.4. The reported initial attacks of 51 vs 298 ms measure the excerpt attack and cannot localize the mix point.

The successful cached run took 44.41 s with 1,268 MiB peak process RSS, host CPU up to 15.21% and at least 19.4 GiB host RAM free. Preparation included a separate interrupted 40 s pass that cached all six CLAP windows before the supervisor observed ffprobe. The final run read these unchanged embeddings. These times describe a warm cache.

Both tools remain outside the player. A signal measurement with known source clocks is required to locate a change. Neither tool is a validated preference judge.

## Blind order checks

Two fresh contexts at batch size one received opposite orders of the same gain-matched clips, with a 1.2 s silent separator. The labels were X and Y. Neither preference nor source filename was exposed. Every stereo excerpt and its mono 16 kHz derivative was measured independently, allowing at most 0.2 LU difference at either input. All model timing below measures generation after loading. The prompts and actual output strings were retained with the experiment.

| Probe | Audio | Result | Seconds | Desktop GPU peak |
| --- | --- | --- | ---: | ---: |
| 01 | Reference D and A, 13 s from each, -14.9 stereo / -18.9 mono LUFS | Chose the first file twice, switching between D and A | 19.92 / 1.56 | 8,788 MiB |
| 02 | First development pair, A and delayed release, -14.3 / -19.3 LUFS | Identical 196-token descriptions down to the truncation in both orders. No verdict. | 7.12 / 5.58 | 8,786 MiB |
| 03 | Same exact bytes as 02, shorter question identical for both orders | Described the same bass continuation twice in the first order, called the release smooth and A abrupt in the second. Missed the instrumental pause. | 7.28 / 3.83 | 8,763 MiB |
| 04 | 74/147 tempo conflict case, identical recording endpoints, -13.9 / -17.5 LUFS | Favored X (A), then described X (new) as cleaner. Second generation truncated before a final decision. | 3.92 / 4.84 | 8,714 MiB |
| 05 | Same 6.51 s mix twice, one copy muted for 600 ms around the acoustic attack, 10 ms ramps, -14.8 / -18.5 LUFS | Named X as defective both times. One correct answer in two orders. | 2.14 / 0.30 | 8,564 MiB |
| 06 | Fixed faders, baseline vs early bass exchange, 9.6 s each, -16.0 / -20.4 LUFS | Described the first option as a clearer pulse in both orders. | 4.25 / 2.39 | 8,662 MiB |
| 07 | Same masked defect as 05 but in two separate single-clip prompts, no comparison labels | Claimed uninterrupted accompaniment in both. | 2.55 / 0.77 | 8,520 MiB |
| 08 | Guitar to acoustic entrance, common recording endpoints, 24.8 and 14.8 s, -14.0 / -17.8 LUFS | Described X twice as synth arpeggios, despite the request to address Y first. Both answers reached 164 tokens without comparing Y. | 6.92 / 5.03 | 8,811 MiB |
| 09 | Random primary holdout, identical clocks and faders, 15.8 s per edit, -15.9 / -19.7 LUFS | Same 16-token claim about X having the clearer low attack and fewer conflicts in both orders. | 2.76 / 0.94 | 8,785 MiB |
| 10 | Secondary holdout with closing voice to instrumental, 20.265 and 12.862 s, -15.1 / -18.8 LUFS | Recognized a closing phrase. Chose X both times. Second explanation contradicted its opening verdict. | 3.75 / 2.83 | 8,799 MiB |
| 11 | A vs the subsequent short bass exchange, same prompt, same baseline PCM and same loudness as 06 | Favored X twice. Reversing the clips reversed the preferred version. | 4.42 / 2.44 | 8,656 MiB |
| 12 | A vs R18 full entrance and power decay, 11.378 and 21.535 s, -15.4 / -18.7 LUFS | Same 18-token preference for X in both orders. | 2.55 / 0.88 | 8,799 MiB |
| 13 | Separate descriptions of the two inputs in 12 without labels | Different descriptions, implausible entrance time in the longer version. | 6.20 / 6.09 | 8,663 MiB |

Probe 03 traced tensor fingerprints. At equal text embeddings the two different waveforms produced different features, encoder states, projections, all 690 audio-token rows as a group and first-token logits. The cosine of the flattened inserted audio embeddings was 0.149. RMS change of first-token logits was 0.0834 with the same leading token. This rules out a constant audio input on this path. It does not explain every repeated phrase or validate order-sensitive judgments.

For the development pair, the comparison includes the same outgoing start and incoming end samples. Delaying the join while preserving both shoulders changes wall-clock clip length from 10.885 s to 15.504 s. The reference D comparison instead fixes duration around each handoff, since its source clocks intentionally differ.

Probe 04 used the same 2.6 s before the earliest edit and 2 s after the incoming song's later dry continuation. The two clip lengths were 13.57 s and 21.273 s. The concatenated pair spans two encoder windows, one item per request. A's first entry was damped by 31.82 dB in the full band. Its restored version lost less than 0.01 dB.

Probe 05 was a diagnostic negative control. An initial validator rejected a one-token answer because the string was shorter than 13 characters. It was corrected to accept short answers before repeating the same two prompts, with no CUDA or resource guard errors. The model failed to follow the defect across both orders. Count a reversal or an incomplete verdict as inconclusive. The explicit mechanical defect and the timing miss in the first baseline listen give two separate reasons to avoid using language output as a quality threshold.

The maximum all-zero run in the actual 16 kHz audio passed to probe 07 measured one sample (0.0625 ms) in the original and 599.5625 ms in the altered copy. The separate prompts reproduced the miss even without X and Y labels. This concerns the tested checkpoint, quantization and prompt protocol. It does not characterize larger models, other precision levels or the model's general music capabilities.

Probe 08 used the selected release and the original mix with the same 1.955 s unedited prefix and 1.665 s suffix. Each order received the actual separator times. The source and inspection of the local audio instead identified an exposed strummed chord preceding the new singer. The middle-band attenuation on that 150 ms pickup was 25.90 dB in A and less than 0.01 dB with the later join. Low-band rises near 0.70 and 1.93 s on the incoming timeline were 1.23 s apart. The stated double kick was unconfirmed. The full monitored test took 32.33 s, with 19.8 GiB or more host RAM free, peak process RSS 2,166 MiB and maximum GPU temperature 61 °C.

Probe 09 supplied the same measured attack time within both edits, 4.2 s from each start. The model chose the modified file then the baseline as their order reversed. The exact same text was emitted with matching question tokens and differing audio features. Independent bass measurements showed a trade-off. The modified file had a 1.51 dB stronger first 100 ms of the new arrival in the combined low band, following a 2.69 dB reduction in the preceding 100 ms. The monitored run took 23.92 s, maximum GPU temperature 59 °C and minimum host RAM available 19.8 GiB.

Probe 10 favored a different file after reversal. Its competing-kick claim was unsupported by the close-rise detector. The second answer described the separator as if it were the musical transition. A distinct instrumental rest occurs in the source itself. The 100 ms K-weighted rise at 1.13 s on the incoming clock is 19.62 dB in that recording, 18.34 dB in the release and 11.87 dB in the power sum of both aligned sources. These three measurements distinguish natural dynamics from the possible contribution of a retained old tail. Total run time was 26.78 s, maximum GPU temperature 59 °C and minimum host RAM available 19.7 GiB.

Probe 11 repeated the question from 06 on the same pair. Each excerpt lasted 9.6 s, measured -16.0 LUFS in stereo and -20.4 LUFS at the mono model input. The first order favored A and the second favored the short exchange, both claiming clearer, more distinct low pulses for the first item. The recorded sum had three close low rises in A and one with the new exchange. The actual input embeddings differed across orders and the text embeddings were identical. The monitored run took 27.09 s with peak GPU temperature 58 °C, 6,830 MiB peak PyTorch allocation and at least 19.8 GiB available host RAM.

Probe 12 kept the first and last dry sources identical, with 2.6 s before the earliest join and 2.0 s after the later incoming endpoint. The NF4 model assigned the same wording and first position to A and then the longer decay. Total monitored time was 23.95 s, 7,048 MiB peak PyTorch allocation and 58 °C maximum. The mono inputs were verified independently at -18.7 LUFS.

Probe 13 presented the same two mono byte streams without the separator, in the opposite order and with an identical single-clip description request. Neither request included file labels, timing hints or a rating. The model gave distinct descriptions and mentioned overlapping voices on A. The 400 ms windows around 6.5 s in A show outgoing and incoming middle levels of -26.57 and -20.84 dBFS. These are track contributions, not evidence that every sound was a voice. In the longer version the model placed the incoming singer near 3 s. The incoming decoder starts at 9.758 s and the first above-half-sample contribution occurs at 9.818 s. The incoming signal around 3 s was zero. Both outputs stopped at the 164-token cap. Total monitored time was 32.27 s, maximum GPU temperature 57 °C and minimum host RAM available 19.8 GiB.

The 13 two-call checks and the two original smoke inputs yielded 28 outputs. The two isolated controls were not blind votes. Repeated first-position responses and incorrect event localization preclude using this protocol as a ranking rule.
