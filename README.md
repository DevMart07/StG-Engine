# StG Engine

StG Engine is a Windows x64 compatibility layer and launcher for a supported Xbox Series game installation you supply. Use it to tune graphics and controls, manage saves and supported mods, and record performance when you need to diagnose a problem.

## Get started

1. Download the Windows installer and SHA-256 file from the [release page](https://github.com/DevMart07/StG-Engine/releases/tag/v0.1.0-rc.4). Check the installer with PowerShell using `Get-FileHash .\StG-Engine-Setup.exe -Algorithm SHA256` and compare the result with the published checksum.
2. Install into a writable StG folder outside the game directory. Open StG Engine and select the game folder in **Game Library**.
3. Choose a graphics preset or tune individual settings. Use **Prepare and Play** to validate and reuse a compatible shader and pipeline cache or prepare required entries. After a successful preparation, Play can reuse that work for the rest of the launcher session.

To upgrade, close StG Engine and select your existing StG install folder in setup. Keep your optional component choices. Retain the launcher and engine as a matched pair and keep your existing configured cache. A launcher-only update does not itself require shader preparation. Keep a backup of your settings and saves.

## What’s included

- Graphics presets, saved settings profiles and individual controls for resolution, population and draw distance. **Mart’s Settings** starts with Series S, Ray Reconstruction Off and Reflex On. **Settings → Controls → Button icons** defaults to Auto when there is no saved choice.
- Series S and Series X game profiles and an automatic loading layout that selects 4+2 Direct on supported PCs and the engine’s automatic layout on other systems.
- A game library, save and backup controls, achievements when compatible progress is available, a managed Mods page, and recording controls in Tools.
- Recommended setup includes VISE 1.2.2 and its bundled ViceHook bridge, input, VFS and Luau support, Kerosene, SumoNoir Achievements, [STGZ VISE Rich Presence v0.4.2](https://github.com/DevMart07/STGZ-VISE-Rich-Presence/releases/tag/v0.4.2) and [VISE Performance](https://github.com/DevMart07/VISE-Performance). On supported RTX hardware, setup acquires the verified DLSS runtime from NVIDIA. Choose Custom to control optional components. Keep one ViceHook loader.
- Performance Recording ships disabled. Enable it in **Tools** when needed. Discord Rich Presence needs the Discord desktop app and uses the built-in public application by default. A valid GTA6_RPC_APP_ID is optional. See the plugin documentation for what it shares.

## Compatibility and support

RC2 was validated on Windows with isolated setup, upgrade, repair and rollback. Real Prepare and Play, gameplay DLSS and VISE operation, Discord display in gameplay and the new recorder’s Save and Finish still need live confirmation on RC2. The installer is unsigned.

Component updates come from their configured official release sources. StG verifies package identity and checks compatibility before installing a managed component. Use the verified StG installer for engine upgrades. Report issues with the StG version, your hardware and a short description of the behavior. Remove personal data and game content before sharing logs.

## Credits and source

Mart leads StG Engine. StG builds on larp and VODKA by SKUZA and contributors, with selected changes from [VODKA Continued](https://codefloe.com/ClemEsBot1/vodka-continued). Thanks to the teams behind [VISE](https://github.com/letilav0/VISE), [Kerosene](https://github.com/ACDevkit/Kerosene), [SumoNoir Achievements](https://github.com/Sumo1433/SumoNoir-Achievements) and their dependencies. See the launcher Credits and bundled component notices for further attribution.

RC2 uses the accepted Phase 14.3 engine source at `af09939a17e4bb3e8b82e732ba4c9fbfbd06ae68` and build identity `phase143-combined-20261229123259`. StG Engine is licensed under GPL-3.0-or-later. The repository and installer supply no game files, saves or gameplay caches. See the [license](LICENSE), [build instructions](BUILD-STG.md), [upstream VODKA documentation and credits](docs/VODKA-UPSTREAM.md) and [shader replacement notes](shaders/replace/README.md).
