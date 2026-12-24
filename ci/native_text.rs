//! Single-use, self-checking native EDIT control. Synthetic inputs only.
#![forbid(unsafe_code)]
use native_text_fixture::Edit;

const TEXT: &str = "Orders فريق التشغيل 2001:0db8:1234:5678:0001:0002:0003:0004";

fn geometry(edit: &Edit, pass: &str) {
    edit.refresh();
    assert_eq!(edit.read(), TEXT);
    // Exclude the ambiguous insertion boundary between the two scripts.
    let latin = [1, 2, 3, 4].map(|i| edit.x(i));
    let arabic = [13, 14, 15, 16].map(|i| edit.x(i));
    let digits = [20, 21, 22, 23].map(|i| edit.x(i));
    println!(
        "NATIVE {{\"phase\":\"{pass}\",\"latin\":{latin:?},\"arabic\":{arabic:?},\"digits\":{digits:?}}}"
    );
    assert!(latin.windows(2).all(|w| w[0] < w[1]));
    assert!(arabic.windows(2).all(|w| w[0] > w[1]));
    assert!(digits.windows(2).all(|w| w[0] < w[1]));
    assert!(
        latin
            .iter()
            .chain(&arabic)
            .chain(&digits)
            .all(|v| (0..894).contains(v))
    );
}

fn arrows(edit: &Edit, index: usize, left: bool, word: &str) {
    edit.select(index, index);
    let start = edit.caret();
    edit.arrow(left);
    let (mid, last) = edit.range();
    let between = edit.caret();
    edit.arrow(!left);
    let final_pos = edit.caret();
    println!(
        "NATIVE {{\"phase\":\"{word}\",\"before\":{index},\"after\":{mid},\"x\":[{start},{between},{final_pos}]}}"
    );
    assert_eq!(mid, last);
    assert_eq!(index.abs_diff(mid), 1);
    assert_eq!(edit.range(), (index, index));
    assert_eq!(start, final_pos);
    assert_eq!(between < start, left);
    assert_ne!(between, start);
    assert_eq!(edit.read(), TEXT);
}

fn main() {
    let guard = |name: &str| std::env::var(name).unwrap_or_default();
    assert_eq!(guard("GITHUB_REPOSITORY_ID"), "1509603043");
    assert_eq!(guard("RUNNER_ENVIRONMENT"), "github-hosted");
    assert_eq!(guard("RUNNER_OS"), "Windows");
    assert_eq!(guard("GITHUB_EVENT_NAME"), "workflow_dispatch");
    let value = {
        let edit = Edit::open(TEXT);
        geometry(&edit, "initial");
        edit.select(7, 11);
        edit.replace("مكتب");
        assert_eq!(edit.read(), TEXT.replace("فريق", "مكتب"));
        edit.undo();
        assert_eq!(edit.read(), TEXT);
        edit.select(14, 14);
        edit.type_letter('س');
        let mut changed = TEXT.to_owned();
        changed.insert(TEXT.char_indices().nth(14).unwrap().0, 'س');
        assert_eq!(edit.read(), changed);
        assert_eq!(edit.range(), (15, 15));
        edit.backspace();
        assert_eq!(edit.read(), TEXT);
        assert_eq!(edit.range(), (14, 14));
        edit.select(20, 24);
        edit.replace("2002");
        assert_eq!(edit.read(), TEXT.replace("2001", "2002"));
        edit.undo();
        assert_eq!(edit.read(), TEXT);
        edit.set("A 🧭 فريق 2001:db8::1");
        edit.select(2, 4);
        edit.replace("B");
        assert_eq!(edit.read(), "A B فريق 2001:db8::1");
        edit.undo();
        assert_eq!(edit.read(), "A 🧭 فريق 2001:db8::1");
        edit.set(TEXT);
        geometry(&edit, "after-edits");
        edit.read()
    };
    let second = Edit::open(&value);
    geometry(&second, "recreated");
    arrows(&second, 2, false, "english-caret");
    arrows(&second, 14, true, "arabic-caret");
    arrows(&second, 21, false, "address-caret");
    println!(
        "NATIVE {{\"phase\":\"complete\",\"units\":{},\"unchanged\":true}}",
        second.read().encode_utf16().count()
    );
}
