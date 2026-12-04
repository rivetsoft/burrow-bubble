// A Rivet's computer on the Integrations page: an entry for each Rivet whose computer is on and,
// unfolded, the computer's tools grouped by app, a switch for each and one for all of an app's
// tools. A tool switched off is blocked: the Rivet doesn't get it. The tools are the ones the
// computer listed last, kept on the server, so showing them wakes no computer. Only a paired
// computer changes them, as with every Rivet setting.

const CTOOLS = { open: "", apps: new Set() };
const CT_OWN = "Shell and files";
// The group the server lists the screen tools in (rivet-computer's SCREEN_APP).
const CT_SCREEN = "Screen";

// A tool's name in words, without its app's part: notes_write_note is "Write note". The screen's
// tools have no app part: list_windows is "List windows".
function ctLabel(t) {
  const own = t.app && t.app !== CT_SCREEN && t.name.includes("_") ? t.name.slice(t.name.indexOf("_") + 1) : t.name;
  const words = own.replace(/[_-]/g, " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

// The tools by group, in the order they were listed: the computer's own first.
function ctGroups(tools) {
  const out = [];
  for (const t of tools) {
    const name = t.app || CT_OWN;
    let g = out.find((x) => x.name === name);
    if (!g) out.push((g = { name, tools: [] }));
    g.tools.push(t);
  }
  return out;
}

// The entry in the blocked list that turns a tool's whole group off, tools the group gets later
// included: "notes_" for a Rivet Notes tool, "-screen" for a screen tool, "-own" for one of the
// computer's own.
function ctMark(t) {
  if (t.app === CT_SCREEN) return "-screen";
  return t.app ? t.name.slice(0, t.name.indexOf("_") + 1) : "-own";
}

function ctOff(blocked, t) {
  return blocked.includes(t.name) || blocked.includes(ctMark(t));
}

// The blocked list after a switch is turned: one tool of a group, or the whole group (no tool).
// A group with every tool off is kept as its one entry. Names no longer listed stay.
function ctSwitched(blocked, group, tool, on) {
  const mark = ctMark(group[0]);
  const names = new Set(group.map((t) => t.name));
  const off = new Set(group.filter((t) => ctOff(blocked, t)).map((t) => t.name));
  for (const t of tool ? [tool] : group) on ? off.delete(t.name) : off.add(t.name);
  const out = blocked.filter((b) => b !== mark && !names.has(b));
  return off.size === group.length ? out.concat(mark) : out.concat([...off]);
}

// The section, added to the page in box, when any Rivet's computer is on.
async function computerTools(box) {
  const ov = await api("GET", "/api/v1/riveting");
  const rivets = (ov.rivets || []).filter((r) => r.computer && r.computer.on && !r.archived);
  if (!rivets.length) return;
  put(box, heading("Computers", 3));
  put(box, list(rivets.map(ctRow)));
}

function ctRow(r) {
  const tools = r.computer.tools;
  const blocked = r.computer.blocked || [];
  const off = tools ? tools.filter((t) => ctOff(blocked, t)).length : 0;
  const sub = !tools ? "Not listed yet" : off ? off + " of " + tools.length + " tools off" : "All " + tools.length + " tools on";
  const open = CTOOLS.open === r.id;
  const save = (next) => act(() => api("PATCH", "/api/v1/riveting/rivets/" + encodeURIComponent(r.id), { computer: { blocked: next } }));
  const fold = btn(open ? "Hide Tools" : "Show Tools", "", () => ((CTOOLS.open = open ? "" : r.id), showPage()), { "aria-expanded": String(open) });
  let more = null;
  if (open && !tools) more = h("div", { class: "ct" }, h("p", { class: "pnote ct-note", text: r.name + "'s computer hasn't listed its tools yet. They show here after " + r.name + " answers a message." }));
  else if (open) more = h("div", { class: "ct" }, [h("p", { class: "pnote ct-note", text: r.name + " doesn't get a tool that's off." + (full() ? "" : " Change them on a paired computer.") }), ctGroups(tools).map((g) => ctGroup(r, g, blocked, save))]);
  return row("computer", r.name + "'s computer", null, sub, fold, more);
}

function ctGroup(r, g, blocked, save) {
  const off = g.tools.filter((t) => ctOff(blocked, t)).length;
  const key = r.id + "/" + g.name;
  const unfolded = CTOOLS.apps.has(key);
  const fold = h("button", { type: "button", class: "rv-fold ct-fold", "aria-expanded": String(unfolded), html: I(unfolded ? "down" : "next", "sm") + esc(g.name), onclick: () => ((unfolded ? CTOOLS.apps.delete(key) : CTOOLS.apps.add(key)), showPage()) });
  const head = h("div", { class: "ct-app" }, [fold, h("span", { class: "grow" }), off && off < g.tools.length ? h("span", { class: "sub", text: off + " off" }) : null, switchBtn(off === 0, "All of " + g.name, (on) => save(ctSwitched(blocked, g.tools, null, on)), !full())]);
  if (!unfolded) return head;
  const tool = (t) => h("div", { class: "ct-tool" }, [h("span", { class: "grow" }, [h("span", { class: "ttl block", text: ctLabel(t) }), t.about ? h("span", { class: "sub block", text: t.about }) : null]), switchBtn(!ctOff(blocked, t), ctLabel(t), (on) => save(ctSwitched(blocked, g.tools, t, on)), !full())]);
  return [head, g.tools.map(tool)];
}
