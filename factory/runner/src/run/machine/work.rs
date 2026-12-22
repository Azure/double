//! Agent work: its work order and prompt, and how the dispatched work ends.
use super::{Recovered, Run, calls::beside, process::locate};
use crate::{
    run::{
        record::{Change, Pending},
        report::reported,
    },
    schema::workflow::{Kind, Step, Workflow},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

impl Run {
    /// The work order for a dispatched agent step. `output` is where the work's result goes
    /// when the runner dispatches it; `submit` accepts a result from any file. The order's
    /// `step` is the step's path: `CALL/STEP` for a step of a workflow a call step runs.
    pub(super) fn order(&self, pending: &Pending) -> Result<Value, String> {
        let step = self.step(&pending.step)?;
        let inputs: BTreeMap<&String, PathBuf> = pending
            .inputs
            .iter()
            .map(|(name, cited)| (name, self.store.path(cited)))
            .collect();
        let output = self
            .store
            .cite(&format!("{}/output.json", self.dispatch(&pending.step)));
        Ok(json!({
            "run": self.record.run,
            "step": pending.step,
            "agent": step.agent,
            "attempt": pending.attempt,
            "inputs": inputs,
            "repairs": self.repair_orders(&pending.step, &pending.inputs),
            "prompt": pending.prompt.as_ref().map(|cited| self.store.path(cited)),
            "output": self.store.path(&output),
            "minutes": step.limits.minutes,
            "reserved": pending.reserved,
            "route_back": self.route_backs(&pending.step)?,
        }))
    }

    /// The route backs of step `path` as `{"to": target, "when": pointer}`, in the order of their
    /// targets in the workflow that defines the step, so a dispatch program can turn a question
    /// its agent asks into a route back. Each target is a path, as the order's `step` is.
    fn route_backs(&self, path: &str) -> Result<Vec<Value>, String> {
        let (workflow, step) = self.located(path)?;
        let branches = &step.transitions.branches;
        Ok(workflow
            .steps
            .iter()
            .filter_map(|target| {
                branches
                    .iter()
                    .find(|branch| branch.route_back.is_some() && branch.to == target.id)
            })
            .map(|branch| json!({ "to": beside(path, &branch.to), "when": branch.when }))
            .collect())
    }

    /// The directory, relative to the run, for the step's next dispatch: its prompt, work
    /// order, output, and logs. Its number is the step's next result number, the first output
    /// location tried.
    fn dispatch(&self, id: &str) -> String {
        format!("dispatch/{id}/{}", self.location(id))
    }

    /// Expands the step's prompt template, `factory/prompts/<workflow>/<step>.md` under the
    /// working directory for the workflow that defines step `id`: keeps the part of each
    /// section that the run's workflow routes, as `sections` describes, replaces each
    /// `{input:NAME}` with the input's retained file and each optional input whose step hasn't
    /// passed with nothing, even when that step takes part in a route back, adds the step's
    /// repair tasks, and retains the result. A line that cites an input other than the step's
    /// own earlier output or one of its optional inputs, which the step neither has nor reads
    /// during a route back, is left out, so a run pinned to an older workflow gets a newer
    /// template without the instructions that need what its workflow doesn't pass. The step's
    /// contract is the one its validation passes after `--contract`: a line that cites
    /// `{contract:N}` stays only for contract `N` or later, and one that cites `{contract:<N}`
    /// only for a contract before `N`, so a run pinned to an older contract gets that contract's
    /// instructions; each `{contract}` becomes the step's contract, and a line that cites it is
    /// left out of a step without one. A step without a `validation`, or whose agent can't run a
    /// command, gets no `{check}`: its prompt leaves out each section that cites `{check}` or
    /// `{draft}`, and the runner still checks its reply. A step without a template is dispatched
    /// without a prompt; its work order still lists the repair tasks.
    pub(super) fn prompt(
        &self,
        id: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<Option<String>, String> {
        let (workflow, step) = self.located(id)?;
        let template = self
            .record
            .workdir
            .join("factory")
            .join("prompts")
            .join(&workflow.name)
            .join(format!("{}.md", step.id));
        let text = match fs::read_to_string(&template) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                let template = template.display();
                return Err(format!("cannot read the prompt `{template}`: {error}"));
            }
        };
        let text = sections(&text, step)
            .map_err(|error| format!("the prompt `{}` {error}", template.display()))?;
        // A declared optional input whose step hasn't passed is empty. Otherwise a step reads
        // the output of a step that routes back to it, and its own earlier output, only during a
        // route back, or, with `reads_own_output`, once it has an earlier output. Its own
        // placeholder reads `none` otherwise, also in a newer prompt that a run pinned to a
        // workflow without `reads_own_output` dispatches.
        let optional = &step.optional_inputs;
        let routed: Vec<&str> = workflow
            .routed_from(&step.id)
            .map(|source| source.id.as_str())
            .chain([step.id.as_str()])
            .collect();
        let contract = step.contract();
        let draft = self.draft(id);
        let known = |name: &str| {
            inputs.contains_key(name)
                || routed.contains(&name)
                || optional.iter().any(|input| input == name)
        };
        let kept = |line: &str| {
            cited(line).all(&known)
                && conditions(line).all(|(_, condition)| condition.admits(contract))
        };
        let cites_check = |line: &str| line.contains("{check}") || line.contains("{draft}");
        let check = match &step.validation {
            Some(argv)
                if text
                    .split_inclusive('\n')
                    .any(|line| kept(line) && cites_check(line))
                    && self.runs_commands(step)? =>
            {
                Some(self.draft_check(workflow, step, argv, inputs, &draft)?)
            }
            _ => None,
        };
        let text = if check.is_some() {
            text
        } else {
            without_check_sections(&text, cites_check)
        };
        let text: String = text
            .split_inclusive('\n')
            .filter(|line| kept(line) && (check.is_some() || !cites_check(line)))
            .map(|line| {
                let line = conditions(line)
                    .filter(|(_, condition)| !matches!(condition, Condition::Named))
                    .fold(line.to_owned(), |line, (tag, _)| line.replacen(tag, "", 1));
                let line = match contract {
                    Some(number) => line.replace("{contract}", &number.to_string()),
                    None => line,
                };
                match &check {
                    Some(check) => line
                        .replace("{check}", check)
                        .replace("{draft}", &draft.display().to_string()),
                    None => line,
                }
            })
            .collect();
        let mut expanded = inputs.iter().fold(text, |text, (name, cited)| {
            let file = self.store.path(cited).display().to_string();
            text.replace(&format!("{{input:{name}}}"), &file)
        });
        for name in optional.iter().filter(|name| !inputs.contains_key(*name)) {
            expanded = expanded.replace(&format!("{{input:{name}}}"), "");
        }
        for name in routed {
            expanded = expanded.replace(&format!("{{input:{name}}}"), "none");
        }
        expanded.push_str(&self.repair_section(id, inputs));
        let relative = format!("{}/prompt.md", self.dispatch(id));
        self.store.retain(&relative, expanded.as_bytes()).map(Some)
    }

    /// Whether step `step`'s agent can run a command: the `tools` its definition
    /// `factory/com.github.copilot/agents/AGENT.agent.md` under the working directory lists
    /// include `shell`. An agent without a definition there, or one whose definition lists no
    /// `tools`, which Copilot reads as every tool, can.
    fn runs_commands(&self, step: &Step) -> Result<bool, String> {
        let Some(agent) = &step.agent else {
            return Ok(true);
        };
        let file = self
            .record
            .workdir
            .join("factory")
            .join("com.github.copilot")
            .join("agents")
            .join(format!("{}.agent.md", agent.to_lowercase()));
        match fs::read_to_string(&file) {
            Ok(text) => {
                Ok(tools(&text).is_none_or(|tools| tools.iter().any(|tool| tool == "shell")))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(format!(
                "cannot read the agent definition `{}`: {error}",
                file.display()
            )),
        }
    }

    /// Where step `id`'s agent writes a draft of its output to run `{check}` on: a file in the
    /// worktree's ignored `target` folder, so the draft is never committed. A called workflow's
    /// step's `id` is its path under the call step, so its draft sits in the call step's folder.
    fn draft(&self, id: &str) -> PathBuf {
        self.record
            .workdir
            .join("target")
            .join("factory-draft")
            .join(format!("{id}.json"))
    }

    /// The step's validation command as an agent runs it on its draft: the same arguments with
    /// the program at the file the runner starts for the real check, `{output}` at the draft's
    /// path and every input at its retained file, followed by `--draft`, so the check leaves out
    /// what builds crates or needs the build image. The check after the agent replies stays
    /// the only verdict.
    fn draft_check(
        &self,
        workflow: &Workflow,
        step: &Step,
        argv: &[String],
        inputs: &BTreeMap<String, String>,
        draft: &Path,
    ) -> Result<String, String> {
        if let Some(folder) = draft.parent() {
            fs::create_dir_all(folder).map_err(|error| {
                format!(
                    "cannot create the draft folder `{}`: {error}",
                    folder.display()
                )
            })?;
        }
        let draft = draft.display().to_string();
        let mut words = self.expand(workflow, step, argv, inputs, None);
        if let Some(program) = words.first_mut()
            && let Some(file) = locate(program, &self.record.workdir)
        {
            *program = file.display().to_string();
        }
        let line = words
            .into_iter()
            .map(|arg| {
                if arg == "{output}" {
                    draft.clone()
                } else {
                    arg
                }
            })
            .chain(["--draft".to_owned()])
            .map(|arg| shell_word(&arg))
            .collect::<Vec<_>>()
            .join(" ");
        // PowerShell runs a quoted program only after `&`.
        Ok(if cfg!(windows) && line.starts_with('\'') {
            format!("& {line}")
        } else {
            line
        })
    }

    /// The dispatched work awaiting a result for step `id`.
    fn dispatched(&self, id: &str) -> Result<Pending, String> {
        match &self.record.pending {
            Some(pending) if pending.step == id && pending.checking.is_some() => Err(format!(
                "step `{id}`'s result is recorded and waits for `runner pin` to check it"
            )),
            Some(pending) if pending.step == id && self.step(id)?.kind != Some(Kind::Command) => {
                Ok(pending.clone())
            }
            _ => Err(format!(
                "step `{id}` has no dispatched work awaiting a result"
            )),
        }
    }

    /// Records an agent's output for its dispatched step and checks it. `command` is recorded
    /// with the attempt it ends and the spending it reports, in the same save as the result.
    pub(crate) fn submit(
        &mut self,
        id: &str,
        output: &Path,
        spent: u64,
        command: Vec<String>,
    ) -> Result<bool, String> {
        let pending = self.dispatched(id)?;
        let bytes = fs::read(output).map_err(|error| format!("cannot read the output: {error}"))?;
        let changed = Change::Submitted {
            step: pending.step,
            attempt: pending.attempt,
            spent,
        };
        let submitted = super::evidence::invocation(command, Some(changed))?;
        self.record.invocations.push(submitted);
        self.complete(id, Some(&bytes), Some(spent), None)
    }

    /// Records how dispatched work ended and checks any output. A `failure`, which names the
    /// program that failed and what went wrong, skips the check.
    /// Spending the work didn't report counts as its whole reservation. Returns whether the
    /// result passed.
    pub(crate) fn complete(
        &mut self,
        id: &str,
        output: Option<&[u8]>,
        spent: Option<u64>,
        failure: Option<(Vec<String>, String)>,
    ) -> Result<bool, String> {
        let pending = self.dispatched(id)?;
        let output = output
            .map(|bytes| self.retain_output(&pending, bytes))
            .transpose()?;
        let spent = spent.unwrap_or(pending.reserved);
        // The step's result is the next one recorded. When it completes a called workflow, the
        // call step's result follows it.
        let index = self.record.results.len();
        self.finish(&pending, output, spent, failure)?;
        Ok(self
            .record
            .results
            .get(index)
            .is_some_and(|result| result.passed))
    }

    /// Cancels dispatched work that never started, such as when the dispatch program can't
    /// be found or reports that it couldn't start the work. Nothing was spent, so the
    /// reservation is released and no attempt is counted.
    pub(crate) fn release(&mut self, id: &str) -> Result<(), String> {
        let pending = self.dispatched(id)?;
        self.record.budget.settle(pending.reserved, 0);
        self.record.pending = None;
        self.save()
    }

    /// Settles dispatched work left by a runner process that stopped, as after any
    /// interruption, charging it as its dispatch program's saved report says. Use it only when
    /// no other process can still submit the work's result.
    pub(crate) fn recover(&mut self, recovered: Recovered) -> Result<(), String> {
        match self.record.pending.clone() {
            Some(pending) if pending.checking.is_none() => self.interrupted(pending, recovered),
            _ => Ok(()),
        }
    }

    /// Where the pending attempt's dispatch keeps its work order and the dispatch program's
    /// logs. `None` when nothing is pending or the pending step is a command.
    pub(crate) fn pending_dispatch(&self) -> Option<PathBuf> {
        let pending = self.record.pending.as_ref()?;
        let step = self.step(&pending.step).ok()?;
        if step.kind == Some(Kind::Command) {
            return None;
        }
        Some(
            self.store
                .path(&self.store.cite(&self.dispatch(&pending.step))),
        )
    }

    /// The file the pending attempt's dispatch program reported giving the agent in place of
    /// its prompt, cited when it lies under the state directory and as reported otherwise.
    pub(super) fn prompt_file(&self) -> Option<String> {
        let folder = self.pending_dispatch()?;
        let file = reported(&folder.join("stdout.log")).prompt?;
        Some(self.store.citation(Path::new(&file)).unwrap_or(file))
    }
}

/// `arg` as one word of a command line for the agent's shell: single quotes, which neither sh
/// nor PowerShell expands inside, around anything but plain path characters.
fn shell_word(arg: &str) -> String {
    let plain =
        |c: char| c.is_alphanumeric() || "_-./:@%+=,".contains(c) || (cfg!(windows) && c == '\\');
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_owned();
    }
    let escaped = if cfg!(windows) {
        arg.replace('\'', "''")
    } else {
        arg.replace('\'', r"'\''")
    };
    format!("'{escaped}'")
}

/// The `tools` an agent definition's front matter lists, as `tools: [a, b]` or as a list of
/// `- a` lines under `tools:`, or `None` when it lists none.
fn tools(definition: &str) -> Option<Vec<String>> {
    let definition = definition.replace("\r\n", "\n");
    let front = definition.strip_prefix("---\n")?.split("\n---").next()?;
    let mut lines = front.lines();
    let value = lines.find_map(|line| line.strip_prefix("tools:"))?.trim();
    let unquote = |tool: &str| tool.trim().trim_matches(['"', '\'']).to_owned();
    if let Some(list) = value
        .strip_prefix('[')
        .and_then(|list| list.strip_suffix(']'))
    {
        return Some(
            list.split(',')
                .map(unquote)
                .filter(|tool| !tool.is_empty())
                .collect(),
        );
    }
    if !value.is_empty() {
        return Some(vec![unquote(value)]);
    }
    Some(
        lines
            .map_while(|line| line.trim_start().strip_prefix("- "))
            .map(unquote)
            .collect(),
    )
}

/// `text` without each Markdown section that has a line that `cites_check`, from the nearest
/// heading before that line to the next heading of the same or a higher level: the
/// instructions to run a draft check that a step without one can't follow. A heading may
/// follow its line's contract conditions, and a line in a fenced code block is never a heading.
fn without_check_sections(text: &str, cites_check: impl Fn(&str) -> bool) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut fenced = false;
    let levels: Vec<Option<usize>> = lines
        .iter()
        .map(|line| {
            let bare = conditions(line).fold((*line).to_owned(), |line, (tag, _)| {
                line.replacen(tag, "", 1)
            });
            if bare.trim_start().starts_with("```") {
                fenced = !fenced;
                return None;
            }
            let level = bare.chars().take_while(|c| *c == '#').count();
            let titled = bare[level..].starts_with([' ', '\t', '\n', '\r']);
            (!fenced && (1..=6).contains(&level) && titled).then_some(level)
        })
        .collect();
    let mut dropped = vec![false; lines.len()];
    for (at, line) in lines.iter().enumerate() {
        if !cites_check(line) {
            continue;
        }
        let Some((start, level)) = (0..=at)
            .rev()
            .find_map(|start| levels[start].map(|level| (start, level)))
        else {
            continue;
        };
        let end = (start + 1..lines.len())
            .find(|next| levels[*next].is_some_and(|next| next <= level))
            .unwrap_or(lines.len());
        dropped[start..end].fill(true);
    }
    lines
        .iter()
        .zip(dropped)
        .filter(|(_, dropped)| !dropped)
        .map(|(line, _)| *line)
        .collect()
}

/// The input names that `line` cites as `{input:NAME}`.
fn cited(line: &str) -> impl Iterator<Item = &str> {
    line.split("{input:")
        .skip(1)
        .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
}

/// A contract condition a prompt line cites.
enum Condition {
    /// `{contract}`: the step's contract, which the line names.
    Named,
    /// `{contract:N}`: contract `N` or later.
    Since(u64),
    /// `{contract:<N}`: a contract before `N`, or none.
    Before(u64),
    /// A condition that doesn't name a number, which no contract meets.
    Unmet,
}

impl Condition {
    fn admits(&self, contract: Option<u64>) -> bool {
        match *self {
            Self::Named => contract.is_some(),
            Self::Since(since) => contract.is_some_and(|contract| contract >= since),
            Self::Before(before) => contract.unwrap_or(0) < before,
            Self::Unmet => false,
        }
    }
}

/// Each contract condition `line` cites, with its text.
fn conditions(line: &str) -> impl Iterator<Item = (&str, Condition)> {
    line.match_indices("{contract").filter_map(|(at, _)| {
        let tag = &line[at..=at + line[at..].find('}')?];
        let rule = &tag["{contract".len()..tag.len() - 1];
        let condition = if rule.is_empty() {
            Condition::Named
        } else {
            let rule = rule.strip_prefix(':')?;
            match rule.strip_prefix('<') {
                Some(before) => before.parse().map_or(Condition::Unmet, Condition::Before),
                None => rule.parse().map_or(Condition::Unmet, Condition::Since),
            }
        };
        Some((tag, condition))
    })
}

/// The line that divides a prompt section, and the line that closes it.
const ELSE: &str = "<!-- else -->";
const END: &str = "<!-- end if -->";

/// Names the section marker a trimmed line starts as: a comment whose first word is `if`,
/// `else`, or `end`, whether or not the rest of the marker is well formed.
fn marker_kind(marker: &str) -> Option<&'static str> {
    let body = marker.strip_prefix("<!--")?.trim_start();
    [
        ("if", "an opening marker"),
        ("else", "a dividing marker"),
        ("end", "a closing marker"),
    ]
    .into_iter()
    .find_map(|(word, kind)| {
        let rest = body.strip_prefix(word)?;
        let whole = rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == '-');
        whole.then_some(kind)
    })
}

/// Keeps the parts of a prompt template that apply to the run's own workflow, so a run pinned
/// to an older definition gets the instructions its routing and inputs follow. A section
/// opens with a line `<!-- if branch POINTER -->` or `<!-- if input NAME -->`, may divide at
/// a line `<!-- else -->`, and closes at a line `<!-- end if -->`. Its first part applies when
/// one of `step`'s branches in the run's workflow has `when: POINTER`, or when the step reads
/// input `NAME`, required or optional; its `else` part applies otherwise. The marker lines are
/// dropped. Sections don't nest; a stray, repeated, or unclosed marker, an opening, dividing,
/// or closing marker without its closing ` -->`, a comment line that starts as a marker
/// (`<!-- if`, `<!-- else`, `<!-- end`) but is none of the three forms, a condition of
/// another kind, or a `POINTER` or `NAME` the workflow syntax doesn't allow (a branch's `when`
/// starts with `/`; an input name is an identifier), is an error that names its line, so no
/// malformed marker reaches the agent as text or selects the `else` part. A well-formed
/// `POINTER` or `NAME` that the run's workflow doesn't have selects the `else` part.
fn sections(template: &str, step: &Step) -> Result<String, String> {
    let applies = |condition: &str| {
        if let Some(pointer) = condition.strip_prefix("branch ") {
            let pointer = pointer.trim();
            if crate::validate::decoded(pointer).is_none() {
                return Err(format!(
                    "whose `{pointer}` isn't a JSON pointer: it doesn't start with `/`"
                ));
            }
            let branches = &step.transitions.branches;
            return Ok(branches.iter().any(|branch| branch.when == pointer));
        }
        let Some(name) = condition.strip_prefix("input ").map(str::trim) else {
            return Err("which is neither `branch POINTER` nor `input NAME`".to_owned());
        };
        if !crate::validate::identifier(name) {
            return Err(format!(
                "whose `{name}` isn't an input name: lowercase ASCII letters, digits, and \
                 hyphens, starting with a letter"
            ));
        }
        let mut read = step.inputs.iter().flatten().chain(&step.optional_inputs);
        Ok(read.any(|input| input == name))
    };
    let mut kept = String::with_capacity(template.len());
    // The open section: the line that opened it, whether its first part applies, and whether
    // the `else` part has begun.
    let mut open: Option<(usize, bool, bool)> = None;
    for (index, line) in template.split_inclusive('\n').enumerate() {
        let number = index + 1;
        let marker = line.trim();
        let opened = marker
            .strip_prefix("<!-- if ")
            .and_then(|rest| rest.strip_suffix(" -->"));
        if opened.is_none()
            && marker != ELSE
            && marker != END
            && let Some(kind) = marker_kind(marker)
        {
            return Err(if marker.ends_with(" -->") {
                format!(
                    "line {number} has `{marker}`, a section marker that is none of \
                     `<!-- if CONDITION -->`, `{ELSE}`, and `{END}`"
                )
            } else {
                format!("line {number} has `{marker}`, {kind} without its closing ` -->`")
            });
        }
        match (opened, marker, open) {
            (Some(_), _, Some((at, ..))) => {
                return Err(format!(
                    "line {number} opens a section inside the one line {at} opens"
                ));
            }
            (Some(condition), ..) => {
                let condition = condition.trim();
                let routed = applies(condition).map_err(|why| {
                    format!("line {number} opens a section on `{condition}`, {why}")
                })?;
                open = Some((number, routed, false));
            }
            (None, ELSE, Some((at, routed, false))) => open = Some((at, routed, true)),
            (None, ELSE, Some((at, _, true))) => {
                return Err(format!(
                    "line {number} has a second `{ELSE}` in the section line {at} opens"
                ));
            }
            (None, END, Some(_)) => open = None,
            (None, ELSE | END, None) => {
                return Err(format!("line {number} has `{marker}` outside a section"));
            }
            _ if open.is_none_or(|(_, routed, other)| routed != other) => kept.push_str(line),
            _ => {}
        }
    }
    match open {
        Some((at, ..)) => Err(format!("line {at} opens a section that no `{END}` closes")),
        None => Ok(kept),
    }
}
