"""Checks on observed UIA names, focus, keyboard transitions and visible frame samples."""
import re


def assess(rows, stage, image):
    verdicts = {}
    def verify(key, condition):
        if key in verdicts:
            raise ValueError("Duplicate UI assertion "+key)
        verdicts[key]=bool(condition)
    windows=[row for row in rows if row["status"]=="window"]
    verify("owned-window",len(windows)==1 and windows[0]["winTitle"]=="Network Twin"
           and windows[0]["active"] and windows[0]["session"]>0)
    if not windows:
        return verdicts
    renderer={s["name"].lower():s["sha"] for s in windows[0]["renderer"] if s["location"]}
    verify("verified-provider",renderer=={
        "opengl32.dll":"f2b6fcd9b8d2b39b8f0db214b30c87aa9ed3dddc4708292c80a932ca124f9f34",
        "libgallium_wgl.dll":"3085cb1029cb3b55ef7236c79e631503875c1eb9fc6b1c76b35a7b7fa7df7c8e"})
    verify("bound-desktop",bool(re.fullmatch("[0-9a-f]{64}",image)))
    series=[e for e in rows if e["status"]=="tree"]
    if len(series)<8:
        verify("enough-frames",False)
        return verdicts
    verify("live-windows-tree",all(s["root"]=="Network Twin" and s["count"]>=5 and s["foreground"]
                                    and s["class"]=="Window Class" for s in series))
    verify("title-and-process",all(s["mode"]=="software" for s in series)
           and [s["iteration"]for s in series]==list(range(len(series))))
    verify("actual-key-input",all(r["pressed"]for r in series[1:]))
    verify("real-paint",all(re.fullmatch(r"\d+x\d+/\d+x\d+/\d+/[0-9a-f]{64}",t["frame"])
           and int(t["frame"].split("/")[2])>20 for t in series))
    verify("frame-changes",len(set(s["frame"]for s in series))>=6)
    verify("closed-observation",rows[-1]["status"]=="observed")
    for scene in series:
        elements=[]
        chunks=[r for r in rows if r["status"]=="elements" and r["iteration"]==scene["iteration"]]
        for chunk in chunks:
            if chunk["start"]!=len(elements):
                raise ValueError("Missing accessibility block")
            elements.extend(chunk["elements"])
        scene["elements"]=elements
    verify("tree-enumeration",all(len(s["elements"])==s["count"] for s in series))
    def where(key):
        return [s for s in series if s["sent"]==key]
    def at(key):
        found=where(key)
        if not found:raise ValueError("Required keyboard operation missing "+key)
        return found[0]
    def names(s):
        return [e["name"]for e in s["elements"]]
    def role(s,name,kind):
        return any(e["name"]==name and e["role"]==kind for e in s["elements"])
    def check_names(s):
        return all(e["name"].strip() for e in s["elements"] if e["active"] and e["tab"])
    def focus(s):
        return s["keyboard"]
    first=series[0]
    verify("initial-names",check_names(first))
    def focused_and_visible(s):
        if not focus(s):
            return False
        if focus(s)=="Network Twin":
            return len(s["focus"])==0
        if len(s["focus"])!=1:
            return False
        widget=s["focus"][0]
        if len(widget["rect"])!=4:
            return False
        x,y,w,h=widget["rect"]
        width,height=windows[0]["screen"]
        return (widget in s["elements"] and widget["name"]==" ".join(focus(s).split())
                and widget["focus"] and widget["active"] and not widget["off"]
                and x>=0 and y>=0 and w>0 and h>0 and x+w<=width and y+h<=height)
    verify("focus-in-visible-window",all(focused_and_visible(s)for s in series))
    verify("forward-focus",focus(series[1]) and focus(series[2]) and focus(series[1])!=focus(series[2]))
    verify("reverse-focus",focus(series[3]) and focus(series[3])==focus(series[1]))
    verify("visible-keyboard-ring",all(len(s["edge"])==3 and min(s["edge"][:2])>=22 for s in series[1:4]))
    verify("finder",role(at("{F6}"),"Find a control","Edit") and focus(at("{F6}"))=="Find a control")
    verify("escape-restores-focus",focus(series[5])==focus(series[3]) and "Find a control" not in names(series[5]))
    target={"S1":"Source ledger","S2":"Request timeline","S3":"S1   Evidence","S4":"S3   Compare"}[stage]
    confirm=at("{ENTER}")
    verify("finder-moves-focus",focus(confirm)==target and "Find a control" not in names(confirm))
    if stage=="S1":
        verify("finder-no-early-action","2 configured members"in names(confirm))
        verify("keyboard-activate","PHYSICAL INPUTS"in names(at("activate0")))
    if stage=="S2":
        verify("timeline",role(at("activate2"),"Request timeline","Text"))
    if stage=="S4":
        verify("study-switch",len({at("^I")["frame"],at("^P")["frame"],at("^3")["frame"]})==3)
        for key,title in (("^I","Incident review"),("^3","Inventory cuts"),("^P","Operation receipts"),("^1","Client journeys")):
            verify("opened-"+title.lower().replace(" ","-"),role(at(key),title,"Text"))
        verify("findings-search",focus(at("^F"))=="Find text, ID or pointer")
        verify("return-to-compare",any("S3 / COMPARE"in n for n in names(at("activate3"))))
    if stage!="S1":
        verify("evidence-route","2 configured members"in names(at("activate1")))
    # The last, shared exercise operates on actual S1 controls inherited by all stages.
    ledger=at("^2")
    inspect=series[ledger["iteration"]-1]
    verify("actual-answer",all(s in names(inspect)for s in (
           "2 configured members","Lower bound","1 observed · E1 · total unknown","ca5a25a1a604fd47")))
    verify("source-ledger","PHYSICAL INPUTS" in names(ledger) and role(ledger,"Find source ID or value","Edit"))
    verify("exercise-selector",any(e["name"] and e["role"]=="ComboBox" for e in ledger["elements"]))
    verify("source-focus",focus(series[ledger["iteration"]+1])=="Find source ID or value")
    verify("filter-selects-B1","l1-2"in names(at("filter"))and "l1-1"not in names(at("filter")))
    row=at("filter")["elements"]
    selected=[i for i,e in enumerate(row) if e["role"]=="Button" and e["name"]=="l1-2"]
    def pair(i):
        if i+1>=len(row) or any(row[k]["off"] or len(row[k]["rect"])!=4 for k in (i,i+1)):
            return False
        button,label=row[i],row[i+1]
        left,top,width,height=button["rect"]
        x,y,w,h=label["rect"]
        sw,sh=windows[0]["screen"]
        return (label["role"]=="Text" and label["name"]=="B / B1" and min(width,w,h,height)>0
                and 0<=left<left+width<=x<x+w<=sw and 0<=top<top+height<=sh
                and 0<=y<y+h<=sh and max(top,y)<min(top+height,y+h))
    verify("filtered-row-content",len(selected)==1 and pair(selected[0]))
    verify("hidden-selection","Selected row is outside the current filter."in names(at("nomatch"))
           and "No matching lines." in names(at("nomatch")))
    verify("recovered-selection",all(n in names(at("clear"))for n in ("l1-1","l1-2"))
           and focus(at("clear"))=="Find source ID or value")
    history=where("^3")[-1]
    verify("history-names",all(role(history,s,"Edit")for s in (
           "Reviewer","Open question","Unresolved step","Next owner","Completed steps")))
    verify("limited-handoff","Limited handoff"in names(at("^4")))
    verify("inherited-controls-named",all(check_names(s)for s in (inspect,ledger,history,at("^4"))))
    def height(scene):
        return next((item["rect"][3] for item in scene["elements"]
                    if item["role"]=="Button" and item["name"]=="Inspection" and len(item["rect"])==4),0)
    base=height(inspect)
    for factor in (150,200):
        zoom=at("zoom"+str(factor))
        check=series[zoom["iteration"]+2]
        verify("app-zoom-"+str(factor),base>0 and abs(100*height(zoom)/base-factor)<6)
        verify("app-zoom-search-"+str(factor),focus(check)=="Find source ID or value"
               and len(check["edge"])==3 and min(check["edge"][:2])>0)
    verify("reset",base>0 and height(series[-1])==base and "2 configured members"in names(series[-1]))
    verify("all-enabled-controls-named",all(check_names(s)for s in series))
    verify("zoom-named-navigation",all(any("Workspace navigation" in n for n in names(at("zoom"+str(f))))for f in (150,200)))
    first_match=at("{F3}")
    recovered=at("clear")
    verify("forward-source-bytes",names(first_match).count("l1-2")==2 and "Bytes [75, 102)" in names(first_match))
    verify("filtered-source-identity",all("Bytes [75, 102)" in names(t)for t in (at("nomatch"),recovered))
           and names(recovered).count("l1-2")==2)
    previous=at("+{F3}")
    verify("previous-source-bytes",names(previous).count("l1-1")==2 and "Bytes [47, 74)" in names(previous))
    start=at("^K")["iteration"]
    track=series[start:]
    verify("alternate-finder-key",focus(track[0])=="Find a control" and role(track[0],"Find a control","Edit"))
    verify("map-table-no-early-action",focus(track[2])=="Map table" and "Member B / B1 / WB" not in names(track[2]))
    verify("map-table",all(role(track[3],text,"Button")for text in ("Member A / A1 / WA","Member B / B1 / WB"))
           and any(text.startswith("Virtual listener ")for text in names(track[3])) and "Selected pool Shop" in names(track[3]))
    verify("map-next-previous",all("Member "+text in names(track[i]) for i,text in [(4,"A · A1"),(5,"B · B1"),(6,"A · A1")]))
    verify("named-member-target",focus(track[9])=="Member B / B1 / WB" and "Member A · A1"in names(track[9]))
    verify("member-keyboard-action","Member B · B1" in names(track[10]) and "Active mappings · WB" in names(track[10]))
    verify("linked-source-record",names(track[11]).count("l1-2")==2 and "Bytes [75, 102)" in names(track[11]))
    verify("map-return-to-selection","Member B · B1" in names(track[12]) and "2 configured members" in names(track[12]))
    return verdicts
