# Changelog

[한국어](CHANGELOG.md) | **English**

## 0.8.1 (2026-12-16)

### Added
- The app checks for a new version when it starts, downloads it, verifies its SHA256 and installs it.

### Changed
- Moved "Check for updates" next to the version and reworded the introduction.
- Help and tooltip text now wraps only at periods and commas.
- The selected tab in the top menu is shown in bold.
- The image panel can be narrowed as far in a wide window as in a small one.
- Stars and text that shrink to fit now scale smoothly, and no longer grow again while a panel narrows.
- Fixed the picture pulsing in size when a panel edge is dragged quickly.

## 0.8.0 (2026-12-16)

### Added
- Recommended samplers and schedulers per checkpoint, set in the model detail window and listed first in the editor. SDXL checkpoints can also have a recommended Clip skip.
- A spark effect circling the picture while it is being generated or analyzed
- A single view of checkpoints and LoRAs that have updates
- An "About" page in Settings (introduction, version, author)
- An installer

### Changed
- The picture you were looking at in the viewer stays selected in the editor.
- The editor shows the picture picked in the gallery. Sorting by "recently modified" only moves works whose pictures changed.
- The chosen search scope is shown as text, and LoRAs can be found by file name or display name.
- Reworded on-screen text to be clearer.
- Dragging a LoRA strength stays within the range written in the model info.
- The large picture keeps its size and position when result thumbnails are hidden or when you switch between videos and images.
- Tidied the counts on the Models tab and the collapsed resolution summary (ratio · size).

## 0.7.0 (2026-12-13)

### Added
- A first-run window for setting the ComfyUI location
- WD14 tagging on your PC, with tagger model downloads
- Choice of analysis engine: Ollama, WD14, Azure OpenAI, ChatGPT, Claude, Gemini
- Translation of prompts into English right before generation
- A recipe collection and "Save as recipe"
- A water background and background settings
- Ctrl+N for a new work on every screen

### Changed
- The app now lives in its executables, `resources\` and `data\`, so the folder can be moved as a whole.
- Results are saved under `Atelier\` in the ComfyUI output folder by default.
- The generate button has a see-through glass look.

## 0.6.0 (2026-12-11)

### Added
- Model detail window: model info, recommended Steps and CFG with ranges, example images and videos, version list
- Downloading models from a pasted CivitAI or Hugging Face address
- Model info from CivArchive
- [ComfyUI-Lora-Manager](https://github.com/willmiao/ComfyUI-Lora-Manager) integration
- Typing width and height directly (the ratio is calculated)
- "Extract prompt" in the result picture menu
- A sound and a Windows notification when generation finishes

### Changed
- Unified progress indicators and notifications.
- Pictures hold their place while loading and then fade in.
- Unified the look and press effect of buttons, dropdowns and chips.

## 0.5.0 (2026-12-07)

### Added
- Viewer and A/B image comparison
- Cover image selection
- Reordering LoRA cards by dragging, trigger chips
- Tags for works and models

### Changed
- Smoother screen transitions and button motion.
- Fixed the picture area shifting with the window size.

## 0.4.0 (2026-12-04)

### Added
- A glass-style design and color themes
- Interface languages: 한국어, English, 日本語, 简体中文, 繁體中文
- Interface font selection
- Gallery sorting (recently modified, date created, name, rating)

### Changed
- Added animation throughout the interface.

## 0.3.0 (2026-12-03)

### Added
- Image analysis with an external service (Azure OpenAI)
- ComfyUI and Ollama status with start and stop, message history
- Preview of the picture while it is being generated
- Keep running in the tray

### Changed
- Fixed the screen shaking while the window was resized.

## 0.2.0 (2026-12-02)

### Added
- LoRA cards (strength, triggers, thumbnail)
- Model info from CivitAI
- Favorites and star ratings
- Dropping a picture to start a new work

### Changed
- Rebuilt the editor so prompts, generation settings and the picture fit on one screen.
- Rarely used controls are folded away.

## 0.1.0 (2026-11-30)

### Added
- Works and takes that keep prompts, generation settings and results together
- Gallery and editor
- Image generation with ComfyUI (Krea 2, Anima, SDXL)
- Prompt extraction from a picture with Ollama
- Upscaling (fast enlarge, detail restore)
- Model downloads
- A command-line tool
