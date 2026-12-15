# Originals of the bundled themes

Unchanged files of VS Code themes. The tests convert them to `../builtin/*.json`, which the application contains. After replacing a file or changing the import run:

```sh
BC_WRITE_THEMES=1 cargo test -p bc-theme --test builtin
```

All are MIT. The texts are in [LICENSES.txt](LICENSES.txt), shipped with every release as `LICENSE-Themes.txt`. The Microsoft files come from the repository, the others from the package published on Open VSX for that version.

| File | Project | Version | Revision | SHA-256 |
|---|---|---|---|---|
| `vscode/dark_modern.json` | [microsoft/vscode](https://github.com/microsoft/vscode) | 1.151.0 | `b0a88f1ae0e7` | `58d4ea55a2a36f65c0d5caf033dfddc4ec7d4b3a5d8b731a84bc36001d26a339` |
| `vscode/dark_plus.json` | [microsoft/vscode](https://github.com/microsoft/vscode) | 1.151.0 | `b0a88f1ae0e7` | `409f33088a5cfd6589384900ef80627787c568d367c25b12f31bc7940936e573` |
| `vscode/dark_vs.json` | [microsoft/vscode](https://github.com/microsoft/vscode) | 1.151.0 | `b0a88f1ae0e7` | `9fc2c16761400632eac6166ff7bb0435c5190a94bffa51ec1ef19b2ce78576b2` |
| `vscode/light_modern.json` | [microsoft/vscode](https://github.com/microsoft/vscode) | 1.151.0 | `b0a88f1ae0e7` | `a90d456cdd7d29fe50d4b8ccc032fd5eb5b7f40ffca7dea62c4f83eeb4760bf4` |
| `vscode/light_plus.json` | [microsoft/vscode](https://github.com/microsoft/vscode) | 1.151.0 | `b0a88f1ae0e7` | `26fbb053bec8ce2b65706d5fcb993da8c19174cfdbf35a49b465236b5ed26203` |
| `vscode/light_vs.json` | [microsoft/vscode](https://github.com/microsoft/vscode) | 1.151.0 | `b0a88f1ae0e7` | `ce562a2ebec8c9a91021afb9ba7c9e8bcf4176df634fec8b77c748b42e3ce748` |
| `one-dark-pro/OneDark-Pro.json` | [Binaryify/OneDark-Pro](https://github.com/Binaryify/OneDark-Pro) | 3.20.7 | `19db06b98d3a` | `b62f0b6e57ab494d32e5acfadb157418e0602f270214159ad6df8612f158778e` |
| `dracula/dracula.json` | [dracula/visual-studio-code](https://github.com/dracula/visual-studio-code) | 2.24.3 | `9726e1f6b51a` | `ae473d11bdef6ad5d3fc3c6cf3a104e98c9fd8a195f13c5cc1699df33a2537eb` |
| `github/dark-default.json` | [primer/github-vscode-theme](https://github.com/primer/github-vscode-theme) | 6.6.1 | `ea6333326821` | `0945c29108889de9de9e176267db2fe9b453e3bc975cc8fd7f0fdcdff9dff4f8` |
| `github/light-default.json` | [primer/github-vscode-theme](https://github.com/primer/github-vscode-theme) | 6.6.1 | `ea6333326821` | `01f30302a5ee3f6f14c5f2b1ee2b66e6d839f07e58e2114c0aaed36f657bed52` |
| `catppuccin/latte.json` | [catppuccin/vscode](https://github.com/catppuccin/vscode) | 3.19.0 | `befc9e6fc419` | `f819183a518e525fb7375d5a84b3c4a2e3b6074ebdd75c973c03944a92679c68` |
| `catppuccin/mocha.json` | [catppuccin/vscode](https://github.com/catppuccin/vscode) | 3.19.0 | `befc9e6fc419` | `ae9a2cd5944a185e5f45c8ff1408342b3ae5ebc317c8238db6fe5fb0402e3e48` |
| `tokyo-night/tokyo-night-color-theme.json` | [tokyo-night/tokyo-night-vscode-theme](https://github.com/tokyo-night/tokyo-night-vscode-theme) | 1.1.2 | `7c0f11eaef32` | `e08d77c898ead9ed129dc18ff4f841e2353477e69ccd6fa7d0610561c31da4d8` |
| `nord/nord-color-theme.json` | [nordtheme/visual-studio-code](https://github.com/nordtheme/visual-studio-code) | 0.19.0 | `69b80f5196b8` | `7e307e98bc3a90785a2630bdb8c2c94352e22f744c6629cdbf3e82329e04a236` |
