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
    // All four literal anchors are evaluated and reported by the driver.
    assert!(
        latin
            .iter()
            .chain(&arabic)
            .chain(&digits)
            .all(|v| (0..894).contains(v))
    );
}

fn rendered(edit: &Edit, pass: &str, start: usize) {
    let original = edit.read();
    let latin = [1, 2, 3, 4].map(|i| edit.highlight_x(i));
    let arabic = [13, 14, 15, 16].map(|i| edit.highlight_x(i));
    let address: Vec<_> = (start..start + 39).map(|i| edit.highlight_x(i)).collect();
    let anchors = [start, start + 1, start + 2, start + 3].map(|i| edit.x(i));
    let monotone = anchors.windows(2).all(|w| w[0] < w[1]);
    // A strictly increasing sequence can still be split by the Arabic run.
    // Check adjacent gaps against one 19-pixel em and reject interleaving.
    let continuous = address
        .windows(2)
        .all(|w| (1..=19).contains(&(w[1] - w[0])))
        && *arabic.iter().max().unwrap() < address[0];
    println!(
        "NATIVE {{\"phase\":\"{pass}\",\"latin\":{latin:?},\"arabic\":{arabic:?},\"address\":{address:?},\"anchors\":{anchors:?},\"anchors_ordered\":{monotone},\"continuous\":{continuous}}}"
    );
    assert_eq!(edit.read(), original);
    assert!(
        latin
            .iter()
            .chain(&arabic)
            .chain(&address)
            .all(|v| (0..885).contains(v))
    );
    assert!(latin.windows(2).all(|w| w[0] < w[1]));
    assert!(arabic.windows(2).all(|w| w[0] > w[1]));
    if pass == "directional-view" {
        assert!(monotone && continuous);
    }
}

fn address_layout(edit: &Edit) {
    // Keep the original boundary readings. A caret at the boundary of two
    // directions can be distinct from the selected glyph's painted location.
    rendered(edit, "literal-view", 20);
    let at = TEXT.find("2001:").expect("synthetic address");
    let mut view = TEXT.to_owned();
    view.insert(at, '\u{200e}');
    edit.set(&view);
    assert_eq!(edit.read(), view);
    rendered(edit, "directional-view", 21);
    for (i, word) in [(2, "english"), (14, "arabic"), (22, "address")] {
        arrows(edit, i, true, &format!("{word}-left"), true);
        arrows(edit, i, false, &format!("{word}-right"), true);
    }
    edit.select(21, 25);
    edit.replace("2002");
    assert_eq!(edit.read(), view.replace("2001", "2002"));
    edit.undo();
    assert_eq!(edit.read(), view);
    // This view has exactly one marker at a known synthetic position. This
    // test never strips direction characters supplied by a user.
    let mut back = edit.read();
    assert_eq!(back.remove(at), '\u{200e}');
    assert_eq!(back, TEXT);
    edit.set(&back);
    assert_eq!(edit.read(), TEXT);
}

/// Compare an unchanged native arrow with the fixture's visual movement
/// policy at unambiguous, single-unit interior positions. The boundary and
/// multi-unit cases are purposefully outside this keyboard experiment.
fn arrows(edit: &Edit, index: usize, left: bool, word: &str, visual: bool) {
    let before_text = edit.read();
    edit.select(index, index);
    let start = edit.caret();
    let a = edit.x(index - 1);
    let b = edit.x(index + 1);
    if visual {
        assert!(a.min(b) < start && start < a.max(b));
    }
    let swapped = visual && a > b;
    edit.arrow(left ^ swapped);
    let (mid, last) = edit.range();
    let between = edit.caret();
    edit.arrow(!(left ^ swapped));
    let final_pos = edit.caret();
    let correct = (between < start) == left;
    println!(
        "NATIVE {{\"phase\":\"{word}\",\"before\":{index},\"after\":{mid},\"x\":[{start},{between},{final_pos}],\"neighbors\":[{a},{b}],\"left\":{left},\"swapped\":{swapped},\"correct\":{correct}}}"
    );
    assert_eq!(mid, last);
    assert_eq!(index.abs_diff(mid), 1);
    assert_eq!(edit.range(), (index, index));
    assert_eq!(start, final_pos);
    if visual {
        assert_eq!(between < start, left);
    }
    assert_ne!(between, start);
    assert_eq!(edit.read(), before_text);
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
    address_layout(&second);
    arrows(&second, 2, false, "english-caret", false);
    arrows(&second, 14, true, "arabic-caret", false);
    arrows(&second, 21, false, "address-caret", false);
    println!(
        "NATIVE {{\"phase\":\"complete\",\"units\":{},\"unchanged\":true}}",
        second.read().encode_utf16().count()
    );
}
