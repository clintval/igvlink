![Banner for igvlink](https://raw.githubusercontent.com/clintval/igvlink/main/.github/img/igvlink_banner.svg)

---

[![Install with bioconda](https://img.shields.io/badge/Install%20with-bioconda-brightgreen.svg)](http://bioconda.github.io/recipes/igvlink/README.html)
[![Anaconda Version](https://anaconda.org/bioconda/igvlink/badges/version.svg)](http://bioconda.github.io/recipes/igvlink/README.html)
[![Build Status](https://github.com/clintval/igvlink/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/clintval/igvlink/actions/workflows/ci.yml?query=branch%3Amain)
[![Coverage Status](https://coveralls.io/repos/github/clintval/igvlink/badge.svg?branch=main)](https://coveralls.io/github/clintval/igvlink?branch=main)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Language](https://img.shields.io/badge/language-rust-dea588.svg)](https://www.rust-lang.org/)

Magically open `igv://` links in [IGV](https://igv.org/doc/desktop/), starting IGV when it is not running.

## Install

Install [IGV desktop](https://igv.org/doc/desktop/#DownloadPage/) 2.17 or newer, then igvlink:

```bash
pixi global install -c conda-forge -c bioconda igvlink
```

```bash
brew install clintval/igvlink/igvlink
```

```bash
cargo install igvlink
```

## Register IGV Deep Links

Make igvlink the handler of `igv://` links, once per user:

```bash
igvlink register
```

Registration saves your shell's `PATH`, so links opened from a browser can still find IGV.

| Platform | What registration does                                                                |
| -------- | ------------------------------------------------------------------------------------- |
| macOS    | Builds a background app at `~/Applications/igvlink.app` that claims the `igv` scheme  |
| Linux    | Writes `igvlink.desktop` and makes it the default for `x-scheme-handler/igv`          |
| Windows  | Adds `HKEY_CURRENT_USER\Software\Classes\igv` to the registry (experimental)           |

Remove it with `igvlink unregister`.

## Try It

- [Go to TP53 on hg38](https://clintval.github.io/igvlink/#igv://load?genome=hg38&locus=TP53)
- [Load the NA12878 exome at EGFR](https://clintval.github.io/igvlink/#igv://load?file=https%3A%2F%2Fs3.amazonaws.com%2Fjbrowse.org%2Fgenomes%2FGRCh38%2Falignments%2FNA12878%2FNA12878.alt_bwamem_GRCh38DH.20150826.CEU.exome.cram&genome=hg38&locus=EGFR)

## Links

An `igv://` link maps onto IGV's [batch port API](https://igv.org/doc/desktop/UserGuide/advanced/external_control/):

| Link                                | Effect                                           |
| ----------------------------------- | ------------------------------------------------ |
| `igv://goto?locus=TP53`             | Go to a locus, a gene, or space-separated loci   |
| `igv://load?genome=hg38&locus=TP53` | Switch genomes, then go to a locus               |
| `igv://load?file=a.bam&locus=TP53`  | Load comma-separated files, then go to a locus   |
| `igv://execute?command=sort%20base` | Run one batch command that changes only the view |

A `load` link also takes `index`, `genome`, `name`, `format`, and `merge`.

Build a link from the command line, with local paths made absolute:

```console
❯ igvlink link sample.bam --genome hg38 --locus TP53
igv://load?file=%2Fdata%2Fsample.bam&genome=hg38&locus=TP53
```

For GitHub, Slack, and email, add `--web` to link through [a redirect page](https://clintval.github.io/igvlink/):

```console
❯ igvlink link --web --genome hg38 --locus TP53
https://clintval.github.io/igvlink/#igv://load?genome=hg38&locus=TP53
```

Open a link from the command line:

```bash
igvlink open 'igv://goto?locus=TP53'
```

## Configuration

| Variable       | Default                                                  | Meaning                     |
| -------------- | -------------------------------------------------------- | --------------------------- |
| `IGVLINK_PORT` | `PORT_NUMBER` in `~/igv/prefs.properties`, else `60151`  | The port IGV listens on     |
| `IGVLINK_IGV`  | The newest `IGV*.app` on macOS, else `igv` on the `PATH` | The command that starts IGV |

When IGV is not running, igvlink starts it with the link's genome, files and locus as IGV's own
command-line arguments, since IGV would undo a locus sent while its startup genome loads. The
command in `IGVLINK_IGV` receives those arguments after its own.

Errors appear as desktop notifications and in `igvlink.log`:

| Platform | Log folder                               |
| -------- | ---------------------------------------- |
| macOS    | `~/Library/Application Support/igvlink/` |
| Linux    | `~/.local/share/igvlink/`                |

## Development

See [CONTRIBUTING.md](CONTRIBUTING.md).
