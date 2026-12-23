use super::*;

pub const CASES: &[&str] = &[
    "baseline",
    "changed-selector",
    "shared-unknown",
    "conditional-regression",
    "reader-drift",
    "lost-check",
    "lost-reader",
    "wrong-terminal",
    "changed-control",
    "unsupported",
    "zero-targets",
    "empty-inventory",
    "partial-inventory",
    "invisible",
    "moving-pages",
    "inherited-rule",
    "conflicting-rules",
    "expired-deviation",
    "recurrence",
    "ambiguous-phrase",
    "bound-phrase",
];

fn key(scope: &Scope, id: &str) -> Subject {
    Subject {
        scope: scope.clone(),
        id: id.into(),
        incarnation: "v1".into(),
    }
}

fn step(action: Action) -> Step {
    Step {
        when: Condition::Always,
        control: Control::Ingress,
        name: "boundary".into(),
        line: 10,
        action,
    }
}

fn row(scope: &Scope, id: &str, action: Action) -> Row {
    Row {
        key: key(scope, id),
        role: Role::Guest,
        member_if: Condition::Always,
        witness: format!("observation-{id}"),
        steps: vec![step(action)],
    }
}

fn capture(s: &Scope, id: &str, t: u64) -> Capture {
    let root = Root {
        id: id.into(),
        utc_seconds: t,
    };
    let page = Page {
        root: root.clone(),
        cut: format!("cut-{id}"),
        index: 0,
        last: true,
        rows: vec![row(s, "Y", Action::Deny)],
    };
    let rule = Rule {
        id: "network".into(),
        revision: 1,
        tenant: s.tenant.clone(),
        network: s.network.clone(),
        realm: s.realm.clone(),
        site: None,
        priority: 1,
        from_utc: 1,
        until_utc: 1000,
        required: Control::Ingress,
    };
    Capture {
        root,
        readers: vec![Reader::One, Reader::Two],
        inventory: Some(Inventory {
            scope: s.clone(),
            pages: vec![page],
        }),
        rules: vec![rule],
    }
}

fn page(c: &mut Capture) -> &mut Page {
    &mut c.inventory.as_mut().expect("example has inventory").pages[0]
}

pub fn example(name: &str) -> Result<Input> {
    example_for(name, "Example")
}

pub fn example_for(name: &str, tenant: &str) -> Result<Input> {
    let s = Scope {
        tenant: tenant.into(),
        network: "Training".into(),
        realm: "Blue".into(),
        site: "West".into(),
    };
    let a = capture(&s, "A", 100);
    let b = capture(&s, "B", 200);
    let question = Question {
        id: "orders".into(),
        revision: 1,
        owner: "service-owner".into(),
        expires_utc: 500,
        roots: [a.root.clone(), b.root.clone()],
        site: s.site.clone(),
        scope: Some(s.clone()),
        role: Role::Guest,
        minimum: 1,
        service: "Orders".into(),
        service_incarnation: "v1".into(),
        goal: Goal::Isolate,
        pinned: None,
    };
    let mut input = Input {
        question,
        phrase: None,
        permitted: vec![s.clone()],
        a,
        b,
        history: vec![],
        deviations: vec![],
    };
    let pass = Action::Deliver(key(&s, "Orders"));
    let uncertain = Condition::When {
        variable: "shared-group".into(),
        equals: true,
    };
    match name {
        "baseline" => {}
        "changed-selector" => {
            input.question.pinned = Some(key(&s, "Y"));
            page(&mut input.b).rows = vec![row(&s, "X", pass)];
        }
        "shared-unknown" | "conditional-regression" => {
            for c in [&mut input.a, &mut input.b] {
                let mut conditional = row(&s, "X", Action::Deny);
                conditional.member_if = uncertain.clone();
                page(c).rows.push(conditional);
            }
            if name == "conditional-regression" {
                page(&mut input.b).rows[1].steps[0].action = pass;
            }
        }
        "reader-drift" => {
            for c in [&mut input.a, &mut input.b] {
                page(c).rows[0]
                    .steps
                    .insert(0, step(Action::LegacyReceipt(key(&s, "Orders"))));
            }
        }
        "lost-check" => page(&mut input.b).rows[0].steps.clear(),
        "lost-reader" => input.b.readers = vec![Reader::One],
        "unsupported" => page(&mut input.b).rows[0].steps[0].action = Action::Unsupported,
        "wrong-terminal" => {
            input.question.goal = Goal::Reach;
            page(&mut input.a).rows[0].steps[0].action = pass;
            let mut target = key(&s, "Orders");
            target.incarnation = "v2".into();
            page(&mut input.b).rows[0].steps[0].action = Action::Deliver(target);
        }
        "changed-control" => page(&mut input.b).rows[0].steps[0].control = Control::Route,
        "zero-targets" => {
            for c in [&mut input.a, &mut input.b] {
                page(c).rows[0].role = Role::Staff;
            }
        }
        "empty-inventory" => page(&mut input.b).rows.clear(),
        "partial-inventory" => page(&mut input.b).last = false,
        "invisible" => input.b.inventory = None,
        "moving-pages" => {
            let p = page(&mut input.b);
            p.last = false;
            let other = Page {
                root: p.root.clone(),
                cut: "changed".into(),
                index: 1,
                last: true,
                rows: vec![],
            };
            input
                .b
                .inventory
                .as_mut()
                .expect("example inventory")
                .pages
                .push(other);
        }
        "inherited-rule" | "conflicting-rules" => {
            let mut r = input.b.rules[0].clone();
            r.site = Some(s.site.clone());
            r.id = "site".into();
            r.required = Control::Zone;
            if name == "inherited-rule" {
                r.priority += 1;
            }
            input.b.rules.push(r);
        }
        "expired-deviation" => {
            for c in [&mut input.a, &mut input.b] {
                page(c).rows[0].steps[0].action = pass.clone();
            }
            input.deviations.push(Deviation {
                id: "temporary".into(),
                reviewer: "reviewer".into(),
                purpose: "training".into(),
                subject: key(&s, "Y"),
                check_id: input.question.id.clone(),
                check_revision: 1,
                rule_id: "network".into(),
                rule_revision: 1,
                from_utc: 1,
                until_utc: 200,
            });
        }
        "recurrence" => {
            let mut h = capture(&s, "H", 50);
            page(&mut h).rows[0].steps[0].action = pass.clone();
            input.history.push(h);
            page(&mut input.b).rows[0].steps[0].action = pass;
        }
        "ambiguous-phrase" | "bound-phrase" => {
            input.permitted.push(Scope {
                realm: "Green".into(),
                ..s
            });
            input.phrase = Some("Which Orders guests changed at West?".into());
            if name == "ambiguous-phrase" {
                input.question.scope = None;
            }
        }
        _ => bail!("unknown cohort example"),
    }
    Ok(input)
}
