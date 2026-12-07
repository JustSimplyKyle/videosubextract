# Interface fonts

Inter is under the SIL Open Font License 1.1 (`Inter-OFL.txt`). Run the
command below from this directory to regenerate the files.

## Inter

The hinted static TTFs from the
[Inter 4.1 release](https://github.com/rsms/inter/releases/tag/v4.1), with
stylistic sets `ss07` (square punctuation) and `ss08` (square quotes) frozen
in. Iced cannot enable OpenType features per text, so the alternates are made
the default glyphs instead:

```sh
nix shell nixpkgs#curl nixpkgs#unzip nixpkgs#python3Packages.opentype-feature-freezer -c sh -euc '
  work=$(mktemp -d)
  curl -fsSL https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip -o "$work/inter.zip"
  unzip -q "$work/inter.zip" -d "$work"
  for weight in Regular Medium SemiBold; do
    pyftfeatfreeze -f ss07,ss08 "$work/extras/ttf/Inter-$weight.ttf" "Inter-$weight.ttf"
  done
  cp "$work/LICENSE.txt" Inter-OFL.txt
  rm -r "$work"
'
```

