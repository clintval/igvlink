![Banner for igvlink](https://raw.githubusercontent.com/clintval/igvlink/main/.github/img/igvlink_banner.svg)

---

Open `igv://` links in [IGV desktop](https://igv.org/doc/desktop/), starting IGV when it is not running.

- [igv://goto?locus=TP53](igv://goto?locus=TP53)
- [igv://load?file=NA12878.exome.cram&genome=hg38&locus=chr17:7661779-7687538](igv://load?file=https%3A%2F%2Fs3.amazonaws.com%2Fjbrowse.org%2Fgenomes%2FGRCh38%2Falignments%2FNA12878%2FNA12878.alt_bwamem_GRCh38DH.20150826.CEU.exome.cram&genome=hg38&locus=chr17:7661779-7687538)

IGV desktop already accepts commands at `http://localhost:60151`, but only while it is running with its port enabled.
An `igv://` link works whether or not IGV is open: igvlink starts IGV, waits for its port, and then passes the request on.
Links work anywhere your operating system opens links: a browser, an HTML report, a notebook, or `open` in a terminal.

## Install

```console
pixi exec -c conda-forge -c bioconda igvlink
brew install clintval/tap/igvlink
cargo install igvlink
```

Each [release](https://github.com/clintval/igvlink/releases) has standalone binaries for macOS, Linux, and Windows.

Then register igvlink as the handler of `igv://` links, once per user:

```console
igvlink register
```

Package managers cannot do this step for you, since it changes settings in your home directory.
The handler remembers the `PATH` of the shell you register from, so it can find IGV even when a browser opens it with a minimal environment.

| Platform | What registration does                                                                                             |
| -------- | ------------------------------------------------------------------------------------------------------------------ |
| macOS    | Builds a small background app at `~/Applications/igvlink.app` that claims the `igv` scheme with Launch Services.  |
| Linux    | Writes `~/.local/share/applications/igvlink.desktop` and makes it the default for `x-scheme-handler/igv`.          |
| Windows  | Adds `HKEY_CURRENT_USER\Software\Classes\igv` to the registry (experimental).                                      |

Remove it with `igvlink unregister`.

## Links

An `igv://` link maps one to one onto IGV's [batch port API](https://igv.org/doc/desktop/UserGuide/advanced/external_control/):

| Link                                            | Effect                                         |
| ----------------------------------------------- | ---------------------------------------------- |
| `igv://goto?locus=chr1:1000-2000`               | Go to a locus, a gene, or space-separated loci |
| `igv://load?file=URL_OR_PATH[,…]&locus=…`       | Load files, optionally with `index`, `genome`, `name`, `format`, and `merge` |
| `igv://load?genome=hg38`                        | Switch genomes                                 |
| `igv://execute?command=sort%20base`             | Run one safe batch command                     |

Build links from the command line, with local paths made absolute:

```console
$ igvlink link sample.bam --genome hg38 --locus TP53
igv://load?file=%2Fdata%2Fsample.bam&genome=hg38&locus=TP53
```

In Markdown, a link is written like any other: `[TP53 in IGV](igv://goto?locus=TP53)`.

Carry out a link without going through the operating system:

```console
igvlink open 'igv://goto?locus=TP53'
igvlink open --dry-run 'igv://goto?locus=TP53'   # print the port URL only
```

## Safety

Any web page can offer an `igv://` link, so igvlink only passes on requests that read data and change the view.
Browsers also ask before they open a link with an external app.
Links through `igv://execute` may only run batch commands that do not write files, change preferences or credentials, run external tools, or quit IGV.
Requests go only to `127.0.0.1`, never through a proxy.

## Configuration

| Variable       | Default                                        | Meaning                     |
| -------------- | ---------------------------------------------- | --------------------------- |
| `IGVLINK_PORT` | `PORT_NUMBER` in `~/igv/prefs.properties`, else 60151 | The port IGV listens on |
| `IGVLINK_IGV`  | The newest `IGV*.app` on macOS, else `igv` on the `PATH` | The command that starts IGV |

Errors from links opened by the operating system appear as desktop notifications.
On macOS and Linux they are also logged to `igvlink.log` next to the handler script: `~/Library/Application Support/igvlink/` on macOS and `~/.local/share/igvlink/` on Linux.

## Development

See [CONTRIBUTING.md](CONTRIBUTING.md).
