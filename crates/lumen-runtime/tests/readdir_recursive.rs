use lumen_runtime::Runtime;
use std::path::Path;

/// Links `link` to the directory `target`. A junction needs no privilege on Windows.
fn link_directory(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, target])
        .output()
        .unwrap()
        .status
        .success());
}

fn run(dir: &Path, source: &str) {
    let source = source.replace("ROOT", &format!("{:?}", dir.to_string_lossy()));
    let mut runtime = Runtime::new();
    runtime
        .eval_module(&source, "readdir_recursive.mjs")
        .unwrap();
}

#[test]
fn readdir_and_opendir_list_subdirectories() {
    let dir = std::env::temp_dir().join(format!("lumen-readdir-tree-{}", std::process::id()));
    for name in ["a", "b/x/y", "empty"] {
        std::fs::create_dir_all(dir.join(name)).unwrap();
    }
    for name in ["0", "a/1", "b/2", "b/x/3", "b/x/y/4"] {
        std::fs::write(dir.join(name), "").unwrap();
    }
    run(
        &dir,
        r#"
        import fs from "node:fs";
        import path from "node:path";
        const root = ROOT;
        const same = (label, found, expected) => {
            const [a, b] = [JSON.stringify(found), JSON.stringify(expected)];
            if (a !== b) throw Error(`${label}: expected ${b}, got ${a}`);
        };
        const local = (names) => names.map((name) => name.split("/").join(path.sep));
        const called = (name, ...args) => new Promise((resolve, reject) => {
            fs[name](...args, (error, value) => (error ? reject(error) : resolve(value)));
        });
        const recursive = { recursive: true }, types = { recursive: true, withFileTypes: true };
        const top = ["0", "a", "b", "empty"];
        const all = local([...top, "a/1", "b/2", "b/x", "b/x/3", "b/x/y", "b/x/y/4"]);

        same("sync", fs.readdirSync(root, recursive), all);
        same("promise", await fs.promises.readdir(root, recursive), all);
        same("callback", await called("readdir", root, recursive), all);
        for (const options of [undefined, {}, { recursive: false }, { recursive: null }]) {
            same("only the top", fs.readdirSync(root, options), top);
            same("only the top", await fs.promises.readdir(root, options), top);
        }
        const bytes = fs.readdirSync(root, { recursive: true, encoding: "buffer" });
        same("buffers", bytes.map((name) => Buffer.isBuffer(name) && name.toString()), all);

        // An entry names its own directory, which starts with the given path.
        const full = (entries) => entries.map((entry) => path.join(entry.parentPath, entry.name));
        const expected = all.map((name) => path.join(root, name));
        const entries = fs.readdirSync(root, types);
        same("types", full(entries), expected);
        same("types promise", full(await fs.promises.readdir(root, types)), expected);
        same("parent of the top", entries[0].parentPath, root);
        same("directories", entries.filter((entry) => entry.isDirectory()).map((entry) => entry.name), ["a", "b", "empty", "x", "y"]);

        const collect = async (dir) => {
            const found = [];
            for await (const entry of dir) found.push(entry);
            return full(found).sort();
        };
        const sorted = [...expected].sort();
        same("opendirSync", await collect(fs.opendirSync(root, recursive)), sorted);
        same("opendir promise", await collect(await fs.promises.opendir(root, recursive)), sorted);
        same("opendir callback", await collect(await called("opendir", root, recursive)), sorted);
        same("opendir top", (await collect(fs.opendirSync(root))).length, top.length);

        const code = (run) => { try { run(); } catch (error) { return error.code; } };
        const missing = path.join(root, "missing");
        for (const method of ["readdirSync", "opendirSync"]) {
            same("missing", code(() => fs[method](missing, recursive)), "ENOENT");
            same("bad option", code(() => fs[method](root, { recursive: "yes" })), "ERR_INVALID_ARG_TYPE");
        }
        for (const method of ["readdir", "opendir"]) {
            const rejected = (options) => fs.promises[method](root, options).catch((error) => error.code);
            same("bad option promise", await rejected({ recursive: 1 }), "ERR_INVALID_ARG_TYPE");
        }
    "#,
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn recursive_readdir_enters_links_and_ends_in_a_cycle() {
    let dir = std::env::temp_dir().join(format!("lumen-readdir-links-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("outside/in")).unwrap();
    std::fs::write(dir.join("outside/in/file"), "").unwrap();
    std::fs::create_dir_all(dir.join("tree")).unwrap();
    std::fs::create_dir_all(dir.join("cycle")).unwrap();
    link_directory(&dir.join("outside"), &dir.join("tree").join("link"));
    link_directory(&dir.join("cycle"), &dir.join("cycle").join("self"));
    run(
        &dir,
        r#"
        import fs from "node:fs";
        import path from "node:path";
        const found = fs.readdirSync(path.join(ROOT, "tree"), { recursive: true });
        const expected = ["link", path.join("link", "in"), path.join("link", "in", "file")];
        if (found.join() !== expected.join()) throw Error(`link: ${found}`);
        const entries = fs.readdirSync(path.join(ROOT, "tree"), { recursive: true, withFileTypes: true });
        if (!entries[0].isSymbolicLink() || entries.length !== 3) throw Error("link entries");
        const cycle = await fs.promises.readdir(path.join(ROOT, "cycle"), { recursive: true });
        if (cycle[0] !== "self" || cycle.length > 300) throw Error(`cycle: ${cycle.length}`);
    "#,
    );
    // Remove the links first, so nothing is deleted through them.
    for link in ["tree/link", "cycle/self"] {
        #[cfg(unix)]
        std::fs::remove_file(dir.join(link)).unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(dir.join(link)).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
