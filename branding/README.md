# StG artwork

StG-Engine-14.4.png is the refined transparent logo for launcher surfaces and Windows icons. The original StG Logo NOBG.png and the existing in-game overlay asset are retained. Run Build-StGIcons.ps1 to package it into the shared Windows icon and PNG. Tauri and NSIS use that ICO. The launcher imports the refined master directly. Existing shortcuts and the current daily entry retain their installed icon. crates/larp-overlay/assets/stg.rgba is the 128px transparent raster for game panels and notices. Retain the earlier BG original as artwork only.
