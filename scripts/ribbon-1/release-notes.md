The Ribbon 1 speech model as a GGUF file, which Librelog downloads when you choose it in Settings. This is not a version of the app.

- **Model:** [Ribbon 1](https://huggingface.co/OpenWhispr/ribbon-1) by OpenWhispr, at revision `54e728bc1eaa755c71c825240fd751088f534d08`, fine-tuned from [NVIDIA Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) (CC BY 4.0).
- **License:** [GNU Affero General Public License v3.0](https://www.gnu.org/licenses/agpl-3.0.html). `LICENSE` is the one OpenWhispr publishes with the model.
- **Changes:** converted from `ribbon-1.nemo` with the `convert-parakeet.py` of [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) 0.6.0 and `convert-parakeet.patch`, then quantized to Q8_0 with its `transcribe-quantize`, by Librelog's `.github/workflows/ribbon-1.yaml`. The weights were not retrained.
- **SHA-256 of `ribbon-1-Q8_0.gguf`:** `1190c446fdd9e476c15c605b074fe2dbc867f91661b5dec5202fea1c2647a323`
