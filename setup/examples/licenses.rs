//! Prints the licenses of everything inside Aegis. Run it in `setup/`, after the browser
//! was built. Fails when a package has no license text.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const TARGET: &str = "x86_64-pc-windows-msvc";
/// Some packages name a license without including its text. Others include the same text.
const TEXTS: [(&str, &str, &str); 5] = [
    ("Apache-2.0", "serde", "LICENSE-APACHE"),
    ("MPL-2.0", "cssparser", "LICENSE"),
    ("BSD-3-Clause", "alloc-no-stdlib", "LICENSE"),
    ("BSL-1.0", "error-code", "LICENSE"),
    ("Unicode-3.0", "icu_provider", "LICENSE"),
];
const MIT: &str = "Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the \"Software\"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.";

/// Code by others inside ANGLE that has its license only in the source.
const ANGLE: [&str; 3] = [
    "common/third_party/xxhash/xxhash.c",
    "third_party/systeminfo/SystemInfo.cpp",
    "third_party/volk/volk.h",
];

/// The comment in a source file that holds its license.
fn notice(source: &str) -> String {
    let comments = source.split("*/").filter_map(|part| part.rsplit_once("/*"));
    comments
        .map(|(_, comment)| comment)
        .find(|c| c.contains("Redistributions in binary form") || c.contains("hereby granted"))
        .expect("the source names its license")
        .trim_start_matches('*')
        .trim()
        .to_owned()
}

fn cargo(arguments: &[&str]) -> String {
    let output = Command::new("cargo")
        .args(arguments)
        .args(["--locked", "--manifest-path", "../Cargo.toml"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn read(path: &Path) -> String {
    String::from_utf8_lossy(&fs::read(path).unwrap())
        .replace("\r\n", "\n")
        .trim()
        .to_owned()
}

/// License files, also those of code a package brings along. Build tools and tests beside
/// that code are not part of the program.
fn license_files(dir: &Path, found: &mut Vec<PathBuf>) {
    #[rustfmt::skip]
    const SKIP: [&str; 9] = [
        "python", "test", "tests", "testing", "examples", "benches", "target", "solaris", "pgo",
    ];
    #[rustfmt::skip]
    const NAMES: [&str; 9] = [
        "license", "licence", "copying", "notice", "copyright", "unlicense", "ofl", "ufl", "patents",
    ];
    const CODE: [&str; 7] = [".rs", ".py", ".h", ".c", ".html", ".toml", ".js"];
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if entry.file_type().unwrap().is_dir() {
            if !SKIP.contains(&name.as_str()) {
                license_files(&entry.path(), found);
            }
        } else if NAMES.iter().any(|n| name.starts_with(n))
            && !CODE.iter().any(|e| name.ends_with(e))
        {
            found.push(entry.path());
        }
    }
}

fn main() {
    let filter = format!("--filter-platform={TARGET}");
    let metadata: Value =
        serde_json::from_str(&cargo(&["metadata", "--format-version=1", &filter])).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let text = |p: &Value, key: &str| p[key].as_str().unwrap_or_default().to_owned();
    let folder = |p: &Value| {
        let manifest = PathBuf::from(text(p, "manifest_path"));
        manifest.parent().unwrap().to_owned()
    };
    // What is linked in, or writes code that is.
    let target = format!("--target={TARGET}");
    let tree = cargo(&[
        "tree",
        "--edges=normal,build",
        &target,
        "--prefix=none",
        "--format={p}",
    ]);
    let used: BTreeSet<String> = tree
        .lines()
        .map(|l| l.split(' ').take(2).collect::<Vec<_>>().join(" "))
        .collect();

    let mut list = String::new();
    let mut texts: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut listed = 0;
    for package in packages {
        let (name, version) = (text(package, "name"), text(package, "version"));
        if !used.contains(&format!("{name} v{version}")) {
            continue;
        }
        listed += 1;
        let terms = text(package, "license");
        let id = format!("{name} {version}");
        list += &format!("{id}\n  {terms}\n  {}\n", text(package, "repository"));
        let authors = package["authors"].as_array().unwrap();
        let authors: Vec<_> = authors.iter().filter_map(Value::as_str).collect();
        if !authors.is_empty() {
            list += &format!("  Authors: {}\n", authors.join(", "));
        }
        let mut found = Vec::new();
        if name == "aegis" {
            // Its folder holds everything else in the repository too.
            found.push(folder(package).join("LICENSE"));
        } else {
            license_files(&folder(package), &mut found);
        }
        let mut own: Vec<String> = found.iter().map(|f| read(f)).collect();
        // The licenses of code inside a package do not speak for the package itself.
        if !found.iter().any(|f| f.parent() == Some(&folder(package))) {
            own.push(if terms.contains("MIT") {
                format!("Copyright (c) the authors of the packages named above\n\n{MIT}")
            } else {
                let (_, donor, file) = TEXTS
                    .iter()
                    .find(|(license, ..)| terms.contains(license))
                    .unwrap_or_else(|| panic!("{id} has no license text ({terms})"));
                let donor = packages.iter().find(|p| p["name"] == *donor).unwrap();
                read(&folder(donor).join(file))
            });
        }
        if name == "mozangle" {
            let angle = folder(package).join("gfx/angle/checkout/src");
            own.extend(ANGLE.map(|file| notice(&read(&angle.join(file)))));
        }
        for license in own.into_iter().filter(|t| !t.is_empty()) {
            texts.entry(license).or_default().insert(id.clone());
        }
    }
    assert_eq!(listed, used.len(), "a package is missing");

    // What Cargo takes from vendor/ and not from crates.io, without what is our own.
    let mut changed: Vec<_> = packages
        .iter()
        .filter(|p| p["source"].is_null())
        .map(|p| text(p, "name"))
        .filter(|name| !name.starts_with("aegis"))
        .collect();
    changed.sort();
    let (count, changed) = (changed.len(), changed.join(", "));

    let line = "=".repeat(80);
    println!(
        "Aegis and the software inside it

Aegis is under the Mozilla Public License 2.0. Its source, with the changed copies of
{count} libraries (folder vendor/), is at https://github.com/Sharingan001/Aegis-browser

Aegis is not made or endorsed by Mozilla, the Servo project or the Tor Project.

The source of each package below is at the address given with it, and at
https://crates.io/crates/NAME/VERSION. SpiderMonkey, Mozilla's JavaScript engine, is in
mozjs_sys. ANGLE by the ANGLE Project Authors, which draws (libEGL.dll and libGLESv2.dll),
is in mozangle. Only these are changed:
{changed}.

The ad blocker uses the lists EasyList, EasyPrivacy and Adblock Warning Removal List by the EasyList authors
(https://easylist.to/), unchanged, under the Creative Commons Attribution-ShareAlike 3.0
Unported license: https://creativecommons.org/licenses/by-sa/3.0/

msvcp140.dll, vcruntime140.dll and vcruntime140_1.dll are Microsoft's Visual C++ runtime,
included under the license terms of Visual Studio.

{line}
{listed} packages
{line}
"
    );
    print!("{list}");
    for (license, packages) in texts {
        let packages = packages.into_iter().collect::<Vec<_>>().join(", ");
        println!("\n{line}\n{packages}\n{line}\n\n{license}");
    }
}
