//! Translate `igv://` links into requests on IGV desktop's batch port, and build new links.
use std::fmt::Write;
use std::path::Path;

use anyhow::{Result, bail};

/// The URL scheme this crate handles.
pub const SCHEME: &str = "igv";

/// A web page that opens the `igv://` link after its `#`, for places that only allow web links.
pub const WEB_OPENER: &str = "https://clintval.github.io/igvlink/#";

/// The HTTP endpoints of IGV's batch port that a link may reach.
pub const ENDPOINTS: [&str; 4] = ["", "load", "goto", "execute"];

/// Query parameters that name a file for IGV's `/load` endpoint, which applies `locus` only after
/// loading a file.
const FILE_PARAMS: [&str; 5] = ["file", "bigDataURL", "sessionURL", "dataURL", "hubURL"];

/// IGV batch commands a link may run: none of them write files, change preferences or
/// credentials, run external tools, or quit IGV.
pub const SAFE_BATCH_COMMANDS: [&str; 43] = [
    "addframes",
    "clear",
    "collapse",
    "colorby",
    "echo",
    "expand",
    "fittracks",
    "genome",
    "goto",
    "gototrack",
    "group",
    "load",
    "loadfile",
    "maxpanelheight",
    "new",
    "overlay",
    "region",
    "remove",
    "renametrack",
    "reset",
    "samplingreadcount",
    "samplingwindowsize",
    "scrolltotop",
    "separate",
    "setaltcolor",
    "setcolor",
    "setdatarange",
    "setlogscale",
    "setrowheight",
    "setsequenceshowtranslation",
    "setsequencestrand",
    "settrackheight",
    "showattributes",
    "showdatarange",
    "sort",
    "sortbyattribute",
    "squish",
    "tofront",
    "tweakdivider",
    "version",
    "viewaspairs",
    "zoomin",
    "zoomout",
];

/// Characters left as they are in the query of a port URL; everything else is percent-encoded.
const QUERY_SAFE: &[u8] = b"%=&+:/,;@!$'()*?~-._";

/// Translate an `igv://` link into the equivalent URL path and query on IGV's batch port.
///
/// ```
/// use igvlink::link::to_port_path;
///
/// let path = to_port_path("igv://goto?locus=chr1:100-200").unwrap();
/// assert_eq!(path, "/goto?locus=chr1:100-200");
/// ```
pub fn to_port_path(link: &str) -> Result<String> {
    let link = link.trim();
    let Some(rest) = strip_scheme(link) else {
        bail!("Not an {SCHEME}:// link: {link}");
    };
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let (endpoint, query) = rest.split_once('?').unwrap_or((rest, ""));
    let endpoint = endpoint.trim_matches('/').to_ascii_lowercase();
    if !ENDPOINTS.contains(&endpoint.as_str()) {
        let known: Vec<String> = ENDPOINTS
            .iter()
            .filter(|name| !name.is_empty())
            .map(|name| format!("{SCHEME}://{name}"))
            .collect();
        bail!(
            "Unknown IGV endpoint {endpoint:?}; expected one of {}",
            known.join(", ")
        );
    }
    let query = encode(query, QUERY_SAFE, false);
    if endpoint == "execute" {
        check_batch_commands(&query)?;
    }
    Ok(if query.is_empty() {
        format!("/{endpoint}")
    } else {
        format!("/{endpoint}?{query}")
    })
}

/// Translate an `igv://` link into the requests on IGV's batch port that carry it out, in order.
///
/// IGV ignores `locus` in a `/load` request without a file, so a link that loads only a genome and
/// goes to a locus becomes a `/load` of the genome followed by a `/goto`.
///
/// ```
/// use igvlink::link::to_port_paths;
///
/// let paths = to_port_paths("igv://load?genome=hg38&locus=TP53").unwrap();
/// assert_eq!(paths, ["/load?genome=hg38", "/goto?locus=TP53"]);
/// ```
pub fn to_port_paths(link: &str) -> Result<Vec<String>> {
    let path = to_port_path(link)?;
    let Some(query) = path.strip_prefix("/load?") else {
        return Ok(vec![path]);
    };
    let key = |pair: &&str| decode(pair.split_once('=').map_or(*pair, |(key, _)| key));
    let pairs: Vec<&str> = query.split('&').collect();
    let has_file = pairs
        .iter()
        .any(|pair| FILE_PARAMS.contains(&key(pair).as_str()));
    let Some(locus) = pairs.iter().rev().find(|pair| key(pair) == "locus") else {
        return Ok(vec![path]);
    };
    if has_file {
        return Ok(vec![path]);
    }
    let rest: Vec<&str> = pairs
        .iter()
        .filter(|pair| key(pair) != "locus")
        .copied()
        .collect();
    let mut paths = Vec::new();
    if !rest.is_empty() {
        paths.push(format!("/load?{}", rest.join("&")));
    }
    paths.push(format!("/goto?{locus}"));
    Ok(paths)
}

/// Translate a `goto` or `load` link into arguments for starting IGV, or `None` when IGV's command
/// line cannot carry it.
///
/// IGV opens its port before its startup genome finishes loading, and the end of that load moves
/// the view to the genome's home chromosome. A link sent to the port during that window is undone,
/// whereas IGV applies a locus given at startup as its last step. A merge choice does not apply to
/// a fresh session, so it is dropped.
///
/// ```
/// use igvlink::link::to_launch_args;
///
/// let args = to_launch_args("igv://load?file=a.bam&genome=hg38&locus=TP53&merge=true").unwrap();
/// assert_eq!(args, ["--genome", "hg38", "--locus", "TP53", "a.bam"]);
/// ```
pub fn to_launch_args(link: &str) -> Option<Vec<String>> {
    let rest = strip_scheme(link.trim())?;
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let (endpoint, query) = rest.split_once('?').unwrap_or((rest, ""));
    let endpoint = endpoint.trim_matches('/').to_ascii_lowercase();
    if endpoint != "goto" && endpoint != "load" {
        return None;
    }
    let mut values: Vec<(String, String)> = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode(key);
        let flag = match (endpoint.as_str(), key.as_str()) {
            (_, "locus") => "--locus",
            ("load", "genome") => "--genome",
            ("load", "file") => "",
            ("load", "index") => "--indexFile",
            ("load", "name") => "--name",
            ("load", "merge") => continue,
            _ => return None,
        };
        let value = decode(value);
        if value.is_empty() || values.iter().any(|(f, _)| f == flag) {
            return None;
        }
        values.push((flag.to_string(), value));
    }
    if values.iter().all(|(flag, _)| flag != "--locus") {
        return None;
    }
    let order = ["--genome", "--indexFile", "--name", "--locus", ""];
    values.sort_by_key(|(flag, _)| order.iter().position(|f| f == flag));
    let mut args = Vec::new();
    for (flag, value) in values {
        if flag.is_empty() {
            // IGV splits --name and --indexFile on commas but takes each file as its own argument.
            args.extend(value.split(',').filter(|f| !f.is_empty()).map(String::from));
        } else {
            args.push(flag);
            args.push(value);
        }
    }
    Some(args)
}

/// Return what follows `igv:` in a link, ignoring the case of the scheme.
fn strip_scheme(link: &str) -> Option<&str> {
    let (scheme, rest) = link.split_once(':')?;
    scheme.eq_ignore_ascii_case(SCHEME).then_some(rest)
}

/// Fail unless every `command` parameter of the query is a safe batch command.
fn check_batch_commands(query: &str) -> Result<()> {
    let commands: Vec<String> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| decode(key) == "command")
        .map(|(_, value)| decode_fully(value))
        .collect();
    if commands.is_empty() {
        bail!("A {SCHEME}://execute link needs a command parameter");
    }
    for command in commands {
        if command.contains(['\r', '\n', '\0']) {
            bail!("A batch command may not contain line breaks");
        }
        let name = command
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !SAFE_BATCH_COMMANDS.contains(&name.as_str()) {
            bail!("Refusing to run the IGV batch command {name:?} from a link");
        }
    }
    Ok(())
}

/// Percent-decode a query value until it stops changing, since IGV decodes some values twice.
fn decode_fully(value: &str) -> String {
    let mut value = value.to_string();
    for _ in 0..8 {
        let decoded = decode(&value);
        if decoded == value {
            break;
        }
        value = decoded;
    }
    value
}

/// Decode a form-encoded query value: `+` is a space and `%XX` is a byte.
fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => match bytes.get(i + 1..i + 3).and_then(hex_pair) {
                Some(byte) => {
                    out.push(byte);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse two hexadecimal digits into the byte they spell.
fn hex_pair(pair: &[u8]) -> Option<u8> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()
}

/// Percent-encode every byte that is not alphanumeric or in `safe`, writing spaces as `+` when
/// `plus` is set.
fn encode(value: &str, safe: &[u8], plus: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || safe.contains(&byte) {
            out.push(char::from(byte));
        } else if plus && byte == b' ' {
            out.push('+');
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Form-encode a query value the way browsers and Python's `urlencode` do.
fn form_encode(value: &str) -> String {
    encode(value, b"-._~", true)
}

/// What an `igv://` link built by [`make_link`] asks IGV to do.
#[derive(Debug, Default, Clone)]
pub struct LinkRequest {
    /// Paths or URLs of the files to load.
    pub files: Vec<String>,
    /// Paths or URLs of index files, one per file.
    pub index: Vec<String>,
    /// A locus, gene, or space-separated list of loci to go to.
    pub locus: Option<String>,
    /// A genome ID (such as `hg38`) or the path or URL of a genome.
    pub genome: Option<String>,
    /// Track names, comma-separated.
    pub name: Option<String>,
    /// Whether to add to the current session (`true`), replace it (`false`), or `ask`.
    pub merge: Option<String>,
}

/// Build an `igv://` link that loads files and genomes, or goes to a locus.
///
/// Local paths that exist are made absolute, since IGV resolves relative paths against its own
/// working directory.
///
/// ```
/// use igvlink::link::{LinkRequest, make_link};
///
/// let request = LinkRequest { locus: Some("TP53".into()), ..LinkRequest::default() };
/// assert_eq!(make_link(&request).unwrap(), "igv://goto?locus=TP53");
/// ```
pub fn make_link(request: &LinkRequest) -> Result<String> {
    if request.files.is_empty() && request.genome.is_none() {
        let Some(locus) = &request.locus else {
            bail!("A link needs at least one of a file, a genome, or a locus");
        };
        return Ok(format!("{SCHEME}://goto?locus={}", form_encode(locus)));
    }
    let joined = |items: &[String]| {
        items
            .iter()
            .map(|item| absolute(item))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut params: Vec<(&str, String)> = Vec::new();
    if !request.files.is_empty() {
        params.push(("file", joined(&request.files)));
    }
    if !request.index.is_empty() {
        params.push(("index", joined(&request.index)));
    }
    if let Some(genome) = &request.genome {
        params.push(("genome", absolute(genome)));
    }
    for (key, value) in [
        ("name", &request.name),
        ("merge", &request.merge),
        ("locus", &request.locus),
    ] {
        if let Some(value) = value {
            params.push((key, value.clone()));
        }
    }
    let query: Vec<String> = params
        .iter()
        .map(|(key, value)| format!("{key}={}", form_encode(value)))
        .collect();
    Ok(format!("{SCHEME}://load?{}", query.join("&")))
}

/// Return a local path that exists as an absolute path, and anything else unchanged.
fn absolute(path: &str) -> String {
    if path.contains("://") || !Path::new(path).exists() {
        return path.to_string();
    }
    std::path::absolute(path).map_or_else(|_| path.to_string(), |p| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case("igv://goto?locus=TP53", Some(vec!["--locus", "TP53"]))]
    #[case("igv://goto?locus=chr1%3A1-100%20chr2%3A5-9", Some(vec!["--locus", "chr1:1-100 chr2:5-9"]))]
    #[case(
        "igv://load?file=%2Fdata%2Fa%20b.bam&index=%2Fdata%2Fa.bai&name=A&genome=hg38&locus=chr7:1-9&merge=true",
        Some(vec!["--genome", "hg38", "--indexFile", "/data/a.bai", "--name", "A", "--locus", "chr7:1-9", "/data/a b.bam"])
    )]
    #[case("igv://load?genome=hg38&locus=TP53", Some(vec!["--genome", "hg38", "--locus", "TP53"]))]
    #[case("igv://load?genome=hg38", None)]
    #[case(
        "igv://load?file=/a.bam,/b%20c.bam&name=a,b&locus=chrA:80-169&merge=true",
        Some(vec!["--name", "a,b", "--locus", "chrA:80-169", "/a.bam", "/b c.bam"])
    )]
    #[case("igv://load?file=a.bam&format=bam&locus=TP53", None)]
    #[case("igv://load?sessionURL=s.xml&locus=TP53", None)]
    #[case("igv://execute?command=sort%20base", None)]
    #[case("igv://goto?locus=TP53&locus=EGFR", None)]
    fn translates_links_into_launch_args(#[case] link: &str, #[case] expected: Option<Vec<&str>>) {
        let expected = expected.map(|args| args.into_iter().map(String::from).collect::<Vec<_>>());
        assert_eq!(to_launch_args(link), expected);
    }

    #[rstest]
    #[case("igv://goto?locus=chr1:1-100", "/goto?locus=chr1:1-100")]
    #[case("igv:///goto?locus=TP53", "/goto?locus=TP53")]
    #[case("IGV://Load?genome=hg38", "/load?genome=hg38")]
    #[case("igv:goto?locus=TP53", "/goto?locus=TP53")]
    #[case("igv://goto?locus=chr1%3A1-100", "/goto?locus=chr1%3A1-100")]
    #[case("igv://goto?locus=TP53 EGFR", "/goto?locus=TP53%20EGFR")]
    #[case("igv://goto?locus=TP53#top", "/goto?locus=TP53")]
    #[case(
        "igv://?hubURL=https://x.org/hub.txt",
        "/?hubURL=https://x.org/hub.txt"
    )]
    #[case("igv://execute?command=sort+base", "/execute?command=sort+base")]
    #[case("igv://goto", "/goto")]
    #[case(" igv://goto?locus=TP53\n", "/goto?locus=TP53")]
    fn translates_links(#[case] link: &str, #[case] expected: &str) {
        assert_eq!(to_port_path(link).unwrap(), expected);
    }

    #[rstest]
    #[case("http://localhost:60151/goto?locus=TP53", "Not an igv:// link")]
    #[case("igvx://goto", "Not an igv:// link")]
    #[case("igv://ping", "Unknown IGV endpoint \"ping\"")]
    #[case("igv://goto:80?locus=TP53", "Unknown IGV endpoint")]
    #[case("igv://execute", "needs a command")]
    #[case("igv://execute?command=exit", "\"exit\"")]
    #[case("igv://execute?command=saveSession%20/tmp/x.xml", "\"savesession\"")]
    #[case("igv://execute?command=snapshot", "\"snapshot\"")]
    #[case("igv://execute?command=preference%20X%20Y", "\"preference\"")]
    #[case("igv://execute?command=sort&command=exit", "\"exit\"")]
    #[case("igv://execute?c%6Fmmand=exit", "\"exit\"")]
    #[case("igv://execute?command=%2573napshot", "\"snapshot\"")]
    #[case("igv://execute?command=goto%250Aexit", "line breaks")]
    #[case("igv://execute?command=", "\"\"")]
    fn refuses_links(#[case] link: &str, #[case] message: &str) {
        let error = to_port_path(link).unwrap_err().to_string();
        assert!(error.contains(message), "{error}");
    }

    #[rstest]
    #[case("igv://goto?locus=TP53", &["/goto?locus=TP53"])]
    #[case("igv://load?genome=hg38&locus=TP53", &["/load?genome=hg38", "/goto?locus=TP53"])]
    #[case("igv://load?locus=TP53&genome=hg19&name=x", &["/load?genome=hg19&name=x", "/goto?locus=TP53"])]
    #[case("igv://load?locus=TP53", &["/goto?locus=TP53"])]
    #[case("igv://load?file=a.bam&locus=TP53", &["/load?file=a.bam&locus=TP53"])]
    #[case("igv://load?genome=hg38", &["/load?genome=hg38"])]
    fn splits_genome_loads_with_a_locus(#[case] link: &str, #[case] expected: &[&str]) {
        assert_eq!(to_port_paths(link).unwrap(), expected);
    }

    #[rstest]
    #[case("a+b%20c", "a b c")]
    #[case("100%", "100%")]
    #[case("%zz%4", "%zz%4")]
    #[case("%C3%A9", "é")]
    fn decodes(#[case] value: &str, #[case] expected: &str) {
        assert_eq!(decode(value), expected);
    }

    #[test]
    fn makes_goto_links() {
        let request = LinkRequest {
            locus: Some("TP53 EGFR".into()),
            ..LinkRequest::default()
        };
        assert_eq!(make_link(&request).unwrap(), "igv://goto?locus=TP53+EGFR");
    }

    #[test]
    fn needs_something_to_link() {
        assert!(make_link(&LinkRequest::default()).is_err());
    }

    #[test]
    fn makes_load_links() {
        let dir = tempfile::tempdir().unwrap();
        let bam = dir.path().join("a.bam");
        std::fs::write(&bam, b"").unwrap();
        let request = LinkRequest {
            files: vec![bam.display().to_string(), "https://x.org/b.bam".into()],
            index: vec!["missing.bai".into()],
            genome: Some("hg38".into()),
            name: Some("A,B".into()),
            merge: Some("false".into()),
            locus: Some("chr1:1-100".into()),
        };
        let expected = format!(
            "igv://load?file={}%2Chttps%3A%2F%2Fx.org%2Fb.bam&index=missing.bai&genome=hg38\
             &name=A%2CB&merge=false&locus=chr1%3A1-100",
            form_encode(&bam.display().to_string())
        );
        assert_eq!(make_link(&request).unwrap(), expected);
    }

    #[test]
    fn makes_relative_paths_absolute() {
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(
            absolute("Cargo.toml"),
            cwd.join("Cargo.toml").display().to_string()
        );
        assert_eq!(absolute("missing.bam"), "missing.bam");
    }
}
