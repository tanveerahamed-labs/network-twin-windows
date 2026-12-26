# Platform study

The question covers one synthetic file, one declared cut and one feature at a time. §§34 and 34B and R43 guide this study. Every result is an offline inference over supplied statements. It never qualifies a product, checks a real system, accepts a service on behalf of its owner or proves fleet completeness.

## Wire contract

Use exactly one externally tagged study under input.study, named multicast, cloud or workload. Each code block is a complete valid document. All arrays are required unless marked optional. All objects reject extra keys. An optional field may be absent or null. Identifiers are case-sensitive ASCII tokens of 1–64 characters using letters, digits, dot, dash, underscore, slash, equals or colon. Addresses are parsed as IP addresses. Do not substitute a blank string for an unknown. Each observations or samples array has at most 48 entries with unique record id. Invalid shapes, invalid values or duplicate record IDs are errors. Evidence order has no precedence. Original byte pointers change with order. Reason IDs and decisions do not.

Write IPv4 as four decimal octets without leading zeros. IPv6 address fields accept expanded, compressed, uppercase and lowercase spellings, including IPv4-mapped values. Do not add brackets, zone suffixes or prefix lengths. Equivalent spellings compare by address. An IPv4-mapped value has the identity and family of its underlying IPv4 address. These rules apply only to multicast sources and groups and workload endpoint addresses. Identifiers keep their original spelling. Evidence hashes and pointers refer to the supplied bytes.

## Multicast

```json
{"format":"ntwin-extend/1","kind":"platform","input":{"study":{"multicast":{
  "target":{"source":"192.0.2.9","group":"239.10.0.1","instance":"red","receiver":"studio-4","start":100,"end":160},
  "criterion":{"owner":"studio","minimum_packets":600},
  "control":{"id":"tree-9","scope":{"source":"192.0.2.9","group":"239.10.0.1","instance":"red","receiver":"studio-4","start":100,"end":160},"upstream":"edge-a","rpf":true,"joined":true,"outgoing":["link-3"]},
  "samples":[{"id":"rx-2","scope":{"source":"192.0.2.9","group":"239.10.0.1","instance":"red","receiver":"studio-4","start":100,"end":160},"observer":"studio-4","complete":true,"packets":600}]
}}}}
```

The target and each scope contain a unicast source and multicast group of one IP family, instance ID, optional receiver ID and start and end in unsigned 64-bit seconds in one file clock. The nonempty interval includes start and excludes end. Scope must match exactly. A missing receiver holds. The optional criterion is bound to this target, with optional owner ID and optional positive unsigned 64-bit minimum_packets. Control is optional with required id and scope and optional upstream ID, rpf and joined booleans and outgoing array of up to 16 distinct interface IDs. A sample requires id and scope and has optional observer ID, complete boolean and unsigned 64-bit packets. Only the named end receiver can observe delivery. A nearby probe, other scope, different time or partial count cannot substitute. Counts are totals for that interval and never added.

For example, `::ffff:192.0.2.9` matches `192.0.2.9` for the group `239.10.0.1`. Pairing that mapped source with `ff3e::1` is a family error. The target, control and every sample must each pass the same family check.

* multicast-control is Clear for exact control with upstream, true rpf, true joined and a nonempty outgoing list. Otherwise Hold. Preserve reported state even without a sample.
* multicast-owner is Clear for a named receiver and complete criterion, otherwise Hold.
* multicast-receiver is Clear for a complete matching receiver count, otherwise Hold. Differing complete totals or a partial exact receiver record alongside full evidence add multicast-conflict Hold.
* multicast-criterion is Block for any complete matching count below the owner's minimum, Clear for consistent complete counts meeting it, otherwise Hold. A measured failure survives missing control and contradictory totals. Clear overall requires all four gates. Silence is never zero.

## Cloud and SD-WAN

```json
{"format":"ntwin-extend/1","kind":"platform","input":{"study":{"cloud":{
  "primary":{"provider":"p","account":"ac","region":"west","zone":"z1","network":"red","resource":"r1","incarnation":"i1","nic":"n1","attachment":"a1","revision":"v7"},
  "fallback":{"provider":"p","account":"ac","region":"west","zone":"z2","network":"red","resource":"r2","incarnation":"i2","nic":"n2","attachment":"a2","revision":"v7"},
  "observations":[
    {"id":"a","lane":"primary","observer":"device","scope":{"provider":"p","account":"ac","region":"west","zone":"z1","network":"red","resource":"r1","incarnation":"i1","nic":"n1","attachment":"a1","revision":"v7"},"complete":true,"permitted":true,"effective_route":"rt1","route_policy":true,"interface_security":true,"overlay":"o1","tunnel":"t1","underlay":"u1"},
    {"id":"b","lane":"fallback","observer":"device","scope":{"provider":"p","account":"ac","region":"west","zone":"z2","network":"red","resource":"r2","incarnation":"i2","nic":"n2","attachment":"a2","revision":"v7"},"complete":true,"permitted":true,"effective_route":"rt2","route_policy":true,"interface_security":true,"overlay":"o2","tunnel":"t2","underlay":"u2"}
  ]
}}}}
```

The two required scopes describe declared legs for the same service at one cut. Every field in a scope is an optional ID. network names the routing scope and revision the orchestrator revision. Each observation requires id, lane (primary or fallback), observer (device or controller) and scope. Optional booleans are complete (coverage), permitted (read authority), route_policy and interface_security (effective allow verdicts). Optional IDs are effective_route and separately overlay, tunnel and underlay. These last three identify individual failure dependencies in file-global namespaces, one per layer per lane. The test covers this pair and those dependencies only. Distinct account, zone, route or attachment names alone never prove diversity.

* cloud-primary and cloud-fallback are Clear only for exact, fully specified scopes with complete, permitted, effective device evidence and all layer IDs. Missing account, revision, coverage or any dependency holds. A fully specified observation for a different scope cannot satisfy the lane. An incompletely named observation on that lane holds.
* Check route policy and interface security separately. Opposite authorized device values for the same field, scope and revision hold that field in either order. Repetition does not break the tie. Each affected lane cites its own evidence and any opposing device on the other lane. A missing value supplies no vote. An uncontested device denial still blocks alongside gaps, conflicting controller intent or a dispute in the other field. The independent shared-dependency check still applies.
* cloud-controller reports the number of intent records. Controller records are optional and cannot prove device installation. Divergent values among authorized observations for the same full scope and revision add cloud-conflict Hold, including device versus controller claims and claims across lanes. Each observation must first match its own lane. Missing intent fields do not overwrite device evidence.
* cloud-diversity is Block for any common overlay, tunnel or underlay ID at the same layer between comparable exact device legs, even with other fields missing. Identical fully named leg targets at the same revision also block. Clear requires both gates Clear, no conflicts and all three layers distinct. Otherwise Hold. No packet delivery or further physical independence is inferred.

The provider, account, region, zone, network, resource, incarnation, NIC and attachment together identify the attachment. Two revisions of that same attachment cannot establish simultaneous paths. In that case cloud-diversity is Hold and Shared dependencies is unverified, even if both versions list the same tunnel. Each lane still reports its own authorized device denials. Different attachments at the declared service cut may have different resource revisions. Their exact device dependencies remain comparable.

## Kubernetes and mesh

```json
{"format":"ntwin-extend/1","kind":"platform","input":{"study":{"workload":{
  "target":{"cluster":"c","namespace":"ns","service":"svc","selector":"app=api","revision":"snap","policy_generation":"g1"},
  "minimum_ready":1,"inventory_complete":true,"expected_slices":["s1","s2"],
  "slices":[
    {"id":"s1","scope":{"cluster":"c","namespace":"ns","service":"svc","selector":"app=api","revision":"snap","policy_generation":"g1"},"complete":true,"endpoints":[{"uid":"u1","address":"192.0.2.1","selected":true,"ready":true,"terminating":false,"sidecar_ready":true,"policy_allows":true}]},
    {"id":"s2","scope":{"cluster":"c","namespace":"ns","service":"svc","selector":"app=api","revision":"snap","policy_generation":"g1"},"complete":true,"endpoints":[{"uid":"u1","address":"192.0.2.1","selected":true,"ready":true,"terminating":false,"sidecar_ready":true,"policy_allows":true}]}
  ]
}}}}
```

The required target and each slice scope have six optional IDs. cluster and namespace denote stable identities. revision pins a single inventory cut. Require positive minimum_ready in 1–48, optional inventory_complete boolean and a list expected_slices of 0–24 distinct IDs. Up to 24 slices require id, scope and endpoints and allow an optional complete boolean. IDs are unique per scope. Limit all slices together to 48 sightings. Each endpoint allows optional uid (immutable workload incarnation), address (IP), selected, ready, terminating, sidecar_ready and policy_allows booleans. The selector and mesh/network policy verdicts are supplied evidence.

* workload-coverage is Clear only for a fully named target, complete inventory, exactly its expected slice IDs and complete exact scopes. A different fully identified scope is ignored. Ambiguous scope or extra in-scope slice holds. An explicitly complete empty inventory can establish zero.
* workload-incarnations reports eligible, draining and repeated sightings. Eligible means selected, ready, nonterminating, sidecar ready and policy allows. One UID counts at most once across slices, including dual addresses. A terminating UID remains visible as draining. Address reuse by its replacement is allowed. Missing identity, address or state holds. Divergent state for one UID or one address claimed by multiple nonterminating UIDs adds workload-conflict Hold and excludes disputed capacity.
* workload-minimum compares distinct eligible incarnations against the required minimum only after complete, consistent coverage and state. Insufficient is Block, sufficient is Clear and incomplete is Hold. Metrics include Eligible incarnations, Draining incarnations and Repeated sightings. This count is never a throughput or delivery measurement.

At a single cut, a nonterminating sighting links the UID to all its valid addresses for collision checks. If u1 claims `192.0.2.1`, u2 is nonterminating at `192.0.2.2` and another u2 sighting at `192.0.2.1` lacks a termination flag, neither UID adds eligible capacity. The missing flag remains a gap. A draining UID with no nonterminating sighting can still release an address to its replacement.

For every study a Block dominates a Hold. A Hold dominates a Clear. The findings preserve each applicable limit alongside failures.

### Individual endpoint addresses at file intake

An endpoint can omit its address or use null. A missing address cannot support readiness. A supplied value must identify an individual endpoint. The reader rejects an unparsable, unspecified, multicast or IPv4 limited broadcast value before issuing a report. This also applies to a mapped IPv4 address and to addresses on slices whose scope would otherwise exclude them. An explicitly wrong value is different from an omitted claim. Checking every supplied field precedes evidence selection. For example, a supplied address of ::ffff:239.192.0.2 invalidates the file. Using null instead leaves that in-scope sighting incomplete. A multicast study still requires a multicast group in its own group field.

## Interpretation notes

A row without read permission cannot prove a policy denial or independence failure. A known foreign scope is excluded even when another scope field is absent. Individual service addresses must identify a valid unicast endpoint, including when an IPv4 address is mapped into IPv6.

An exactly scoped controller entry that states none of the six path or policy fields is a record of a source only. It is counted and cannot invalidate independently complete device observations. A controller entry that actually makes a claim needs affirmative read permission for comparison. A matching device entry still needs its fields and authority. An ambiguously scoped record remains a gap.
