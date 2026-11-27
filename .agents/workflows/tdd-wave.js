export const meta = {
  name: 'tdd-wave',
  description: 'Build lanes of the sdl rebuild: a Sonnet builder per lane working red to green, one Opus review of each lane by reading the code, one Sonnet fixer applying it',
  whenToUse: 'Run for the lanes of a rebuild. args names the lanes, what each waits for, the seam each is tested at, and the slices of behaviour each builds.',
  phases: [
    { title: 'Build', detail: 'one Sonnet builder per lane: one failing test, then the code to pass it, per slice', model: 'sonnet' },
    { title: 'Review', detail: 'one Opus reviewer reads each finished lane once', model: 'opus' },
    { title: 'Fix', detail: 'one Sonnet fixer applies the review to the lane, once', model: 'sonnet' },
    { title: 'Red team', detail: 'one Opus agent reads the whole diff from the spec commit to the end; reported, not acted on', model: 'opus' },
  ],
}

// args: {
//   wave: string,                      name of the run
//   spec: string,                      path of the build contract
//   notes: string,                     repo facts every agent needs (toolchain path, and so on)
//   dir: string,                       the working copy every lane shares (absolute path)
//   base: string,                      the jj revision of the spec: the final red-team pass reads the diff from it to the working copy
//   lanes: [{
//     name: string,                    short name of the lane
//     after: string[],                 lanes that must finish first: the crates this one compiles against
//     gate: string[],                  commands for this lane's own crates; all must pass with no warning
//     owns: string[],                  the only paths the lane may edit, relative to dir
//     seam: string,                    the public interface its tests go through, confirmed by the owner
//     spec_sections: string,           which parts of the spec it builds
//     slices: string[],                behaviours, in build order, one test each
//     commit: string,                  the description of the lane's revision: one sentence, 14 words at most, no quotes
//   }]
// }
//
// Per lane: builders, then ONE review, then ONE fixer. No finding is checked by a further agent:
// the fixer weighs each finding against the code as it fixes, and the lane's gate checks the result.
// Each lane's work is split out of the shared working-copy change into its own jj revision when its
// build passes, and the reviewer reads that revision's diff, not the code end to end.

const wave = args && typeof args === 'object' ? args : {}
const lanes = Array.isArray(wave.lanes) ? wave.lanes : []
if (!lanes.length) {
  log('No lanes given: nothing to build.')
  return { ran: false, reason: 'args.lanes is empty' }
}

const SPEC = wave.spec || '.fleet/docs/SPEC-tui.md'
const NOTES = wave.notes || ''
const DIR = wave.dir || '.'
// One builder builds a whole lane (ruled 2026-11-25).
const CHUNK = 100000

// The lanes form a small graph: a lane starts when the lanes it compiles against have finished.
const byName = new Map(lanes.map(l => [l.name, l]))
const problems = []
for (const lane of lanes) {
  if (!lane.name) problems.push('a lane has no name')
  if (!Array.isArray(lane.gate) || !lane.gate.length) problems.push(`${lane.name}: no gate commands`)
  if (!Array.isArray(lane.owns) || !lane.owns.length) problems.push(`${lane.name}: no paths it may edit`)
  if (!Array.isArray(lane.slices) || !lane.slices.length) problems.push(`${lane.name}: no slices`)
  if (!lane.seam) problems.push(`${lane.name}: no seam`)
  if (!lane.commit || /["'`$\\]/.test(lane.commit) || lane.commit.trim().split(/\s+/).length > 14) {
    problems.push(`${lane.name}: its commit description is missing, has a quote or a shell character, or is over 14 words`)
  }
  for (const dep of lane.after || []) {
    if (!byName.has(dep)) problems.push(`${lane.name}: waits for an unknown lane "${dep}"`)
  }
}
const visited = new Map()
function visit(lane, path) {
  if (visited.get(lane.name) === 'done') return
  if (visited.get(lane.name) === 'open') {
    problems.push(`lanes wait on each other: ${[...path, lane.name].join(' -> ')}`)
    return
  }
  visited.set(lane.name, 'open')
  for (const dep of lane.after || []) {
    const next = byName.get(dep)
    if (next) visit(next, [...path, lane.name])
  }
  visited.set(lane.name, 'done')
}
lanes.forEach(lane => visit(lane, []))
if (problems.length) {
  log(`The lanes are not well formed: ${problems.join('; ')}`)
  return { ran: false, reason: 'the lanes are not well formed', problems }
}

const GATE_SCHEMA = {
  type: 'object',
  properties: {
    passed: { type: 'boolean' },
    warnings: { type: 'boolean' },
    output: { type: 'string' },
  },
  required: ['passed', 'warnings', 'output'],
}
const QUESTIONS_SCHEMA = {
  type: 'array',
  items: {
    type: 'object',
    properties: { about: { type: 'string' }, question: { type: 'string' } },
    required: ['about', 'question'],
  },
}
const BUILD_SCHEMA = {
  type: 'object',
  properties: {
    slices: {
      type: 'array',
      items: {
        type: 'object',
        properties: {
          slice: { type: 'string' },
          test: { type: 'string' },
          red: { type: 'string' },
          green: { type: 'boolean' },
        },
        required: ['slice', 'test', 'red', 'green'],
      },
    },
    files: { type: 'array', items: { type: 'string' } },
    questions: QUESTIONS_SCHEMA,
    gate: GATE_SCHEMA,
    revision: { type: 'string' },
  },
  required: ['slices', 'files', 'questions', 'gate'],
}
const FINDINGS_SCHEMA = {
  type: 'object',
  properties: {
    findings: {
      type: 'array',
      items: {
        type: 'object',
        properties: {
          file: { type: 'string' },
          line: { type: 'integer' },
          summary: { type: 'string' },
          scenario: { type: 'string' },
        },
        required: ['file', 'line', 'summary', 'scenario'],
      },
    },
  },
  required: ['findings'],
}
const FIX_SCHEMA = {
  type: 'object',
  properties: {
    fixed: {
      type: 'array',
      items: {
        type: 'object',
        properties: { summary: { type: 'string' }, test: { type: 'string' }, change: { type: 'string' } },
        required: ['summary', 'test', 'change'],
      },
    },
    not_fixed: {
      type: 'array',
      items: {
        type: 'object',
        properties: { summary: { type: 'string' }, why: { type: 'string' } },
        required: ['summary', 'why'],
      },
    },
    questions: QUESTIONS_SCHEMA,
    gate: GATE_SCHEMA,
    revision: { type: 'string' },
  },
  required: ['fixed', 'not_fixed', 'questions', 'gate'],
}

function house(lane) {
  return [
    `You work in the lane "${lane.name}" of "${wave.wave || 'the rebuild'}".`,
    `The working copy is ${DIR}. Run every command there and use paths under it.`,
    'Other lanes are changing other crates in this same working copy while you work. The workspace as a whole does not compile during this build and is not meant to: old code that used what was removed is being replaced, not kept alive. Your own crates, and the crates they depend on, do compile. Never run a command over the whole workspace unless your gate names it, and never change a crate you do not own to make something compile.',
    `The build contract is ${SPEC} (inside the working copy). Read ${lane.spec_sections || 'the sections your slices name'} end to end before you write anything.`,
    NOTES ? `Repo facts:\n${NOTES}` : '',
    'Rules that hold for every agent:',
    `- Edit only these paths: ${lane.owns.join(', ')}. If the work needs a change anywhere else, do not make it: report it under "questions".`,
    '- Nothing beyond the spec. A status, guard, check, fallback or mechanism the spec does not state is a question to report, never code to add.',
    '- Use an existing crate before writing a capability by hand. A dependency the workspace does not already have is a question, not an addition.',
    '- No `unsafe`, no `#[allow]`, no `#[expect]`. Tests return `Result` and use `?`.',
    '- Never type a lint flag, a target directory or a rustflag on a cargo command. Never run `cargo build --release`.',
    '- Never run `git`. Of `jj`, run only `jj diff`, `jj status`, `jj log`, and the one `jj split` your instructions give you, if they give one. Never describe, squash, abandon, rebase, edit or move a change.',
    '- Never read or write `~/Music` or `~/.config/sdl`, and never start the `sdl` binary. Tests use temp directories.',
  ].filter(Boolean).join('\n')
}

const TDD = [
  'How to build, without exception:',
  '- One slice at a time, in the order given. For each slice: write ONE test, run it, and see it fail for the right reason. Only then write the least code that makes it pass. Then run it and see it pass. Do not write the next test before this one is green.',
  '- Do not write several tests first and the code after. Do not add code for a later slice.',
  '- A test goes through the seam named below and nowhere else: it calls the public interface and checks what a caller can observe. It does not reach into private items, and it does not check a result through a side channel (for example by querying a table directly when the interface can answer).',
  '- The expected value in an assertion comes from the spec or a worked example written out as a literal. It is never computed the way the code computes it.',
  '- Name each test as the behaviour it proves, in plain words.',
  '- Do not refactor inside the loop. If the code wants restructuring, say so in your report.',
  '- If a slice cannot be built as the spec states it, stop that slice and report it under "questions". Go on with later slices only if they do not depend on it.',
].join('\n')

const FIRST = 'Before the first slice: if one of your crates does not compile because the contract changed under it, make it compile by replacing or removing what used the removed items. Old tests bound to removed items are deleted, not repaired: tests at the seam replace them. Old code in your paths that the spec no longer asks for is deleted. Then begin the slices.'

function gateText(lane) {
  return `When you are done, run your lane's gate, in this order: ${lane.gate.map(c => '`' + c + '`').join(', ')}. Every command must pass and print no warning. Fix what your own change caused; a failure you cannot trace to your change is a question. Report "passed" and "warnings" truthfully and put the last lines of the failing command's output in "output" (empty when all pass).`
}

// Every lane edits the one shared working-copy change. When a lane's work passes its gate it is
// split out into a revision of its own, below the working copy, so the lanes stack.
function commitText(lane, message) {
  const paths = lane.owns.map(p => `'${p}'`).join(' ')
  return [
    'Then, only if the gate passed clean, put this lane\'s work in a revision of its own. Run this as a command on its own, with nothing else in the same shell command:',
    `jj split -m "${message}" ${paths}`,
    'It moves every change under your paths out of the shared working-copy change into a new revision below it; the files on disk do not change, and other lanes\' files stay where they are. If jj says another operation ran at the same time, or that the working copy is stale, run `jj status` and run the split once more. If it says there is nothing to split, say so in your report.',
    `Then read the new revision's ID with: jj log --no-graph -r 'description(substring:"${message}")' -T 'change_id.short() ++ "\\n"'`,
    'Return that ID as "revision". Run no other jj command that changes anything.',
  ].join('\n')
}

function buildPrompt(lane, slices, done, last) {
  return [
    house(lane),
    `The seam your tests go through: ${lane.seam}`,
    TDD,
    done.length ? '' : FIRST,
    done.length
      ? `Already built in this lane by the builder before you (do not redo; read the code first):\n${done.map(d => `- ${d.slice} (test: ${d.test})`).join('\n')}`
      : '',
    `Your slices, in order (a slice may already be partly in the code if a builder before you was cut off: read the code first, and build only what is missing):\n${slices.map((s, i) => `${i + 1}. ${s}`).join('\n')}`,
    gateText(lane),
    last ? commitText(lane, lane.commit) : '',
    'Return: for each slice, the slice text, the test\'s name, in "red" the line of test output that showed it failing before you wrote the code, and whether it is green now; every file you created or changed; your questions; the gate result.',
  ].filter(Boolean).join('\n\n')
}

const QUESTIONS = [
  'Spec. Does the code do exactly what the spec sections state, no less and no more? Report behaviour the spec states that is missing or wrong, and anything built that the spec does not state (an extra status, guard, fallback, option or mechanism).',
  'Data. Can this code lose, corrupt or half-write data? Work through: the process killed between any two steps, a task cancelled or dropped at any await, two tasks acting on the same song or file at once, a full disk, a file changed or removed by hand between a check and its use, a restart in the middle of a queue. Report only a concrete sequence of events that ends in a wrong state.',
  'Tests. Would a new test still pass if the code under it were wrong or deleted? Does one reach past the public interface or check through a side channel? Is a behaviour in the slices left with no test?',
  'Rulings. Look for `unsafe`, `#[allow]` or `#[expect]`; a capability written by hand that a workspace crate already provides; a second pathway for a behaviour that already has one; a raw library error shown to the owner; blocking work on the async runtime that can stall other tasks; anything that would draw the screen while nothing changes.',
]

function reviewPrompt(lane, built) {
  const diff = built.revision
    ? `jj diff -r ${built.revision}`
    : `jj diff ${lane.owns.map(p => `'${p}'`).join(' ')}`
  return [
    `You are the one reviewer of this lane, and you review it once. You review a DIFF. Do not edit any file, do not run the build or the tests, do not start any program. Work inside ${DIR}.`,
    `Lane "${lane.name}". Its work is ${built.revision ? `the revision ${built.revision}` : 'the uncommitted changes under its paths'}. Read it with: ${diff} (add --stat first for its outline). That diff is what you review.`,
    `Read beyond the diff only when a hunk cannot be judged without it: the definition a changed line calls, the caller of a changed function, or the passage of the build contract (${SPEC}) that a hunk implements. Do not read files end to end, do not read the contract end to end, and do not read code the diff neither touches nor depends on.`,
    `The lane was asked to build these slices, tested at this seam: ${lane.seam}\n${lane.slices.map((s, i) => `${i + 1}. ${s}`).join('\n')}`,
    `Read the diff with these four questions in mind:\n${QUESTIONS.map((q, i) => `${i + 1}. ${q}`).join('\n')}`,
    'Report only defects that matter: something that would lose or corrupt data, break a behaviour the spec states, or let a broken behaviour pass its tests. A finding needs a file, a line, a one-sentence statement of the defect, and a scenario: the concrete inputs or sequence of events and the wrong result that follows. Report each defect once, however many questions it touches. Do not report style, naming, wishes, or a missing test for code that plainly works. Report nothing you have not traced in the code. An empty list is the right answer when the code holds.',
  ].filter(Boolean).join('\n\n')
}

function fixPrompt(lane, findings) {
  return [
    house(lane),
    `The seam tests go through: ${lane.seam}`,
    'A reviewer read this lane once and reported the defects below. Nobody has checked them: weigh each against the code as you go. For each one, in order: if the code shows the reviewer is wrong, or the spec asks for exactly what the code does, do not change anything and list it under "not_fixed" with the reason. Otherwise write a test at the seam that fails because of the defect and see it fail, then make the smallest change that fixes it and see the test pass. Where a defect cannot be shown by a test at the seam, fix it and say so in "test". If fixing one would need a change outside your paths, or something the spec does not state, or would break a crate another lane relies on, do not fix it: list it under "not_fixed" with the reason.',
    `Defects:\n${findings.map((f, i) => `${i + 1}. ${f.file}:${f.line} ${f.summary}\n   Scenario: ${f.scenario}`).join('\n')}`,
    'The lane\'s build is already in a revision of its own, which must not be changed: your fixes are new changes in the working copy.',
    gateText(lane),
    commitText(lane, `${lane.commit} (review fixes)`),
    'If you changed nothing, skip the split and return no revision.',
    'Return what you fixed (the finding, the test that now proves it, the change), what you did not fix and why, your questions, the gate result, and the revision.',
  ].join('\n\n')
}

async function build(lane) {
  const chunks = []
  for (let i = 0; i < lane.slices.length; i += CHUNK) chunks.push(lane.slices.slice(i, i + CHUNK))
  const done = []
  const files = new Set()
  const questions = []
  let gate = null
  let revision = null
  for (let i = 0; i < chunks.length; i++) {
    let result = null
    // A builder whose call is lost (a dropped connection) is asked once more: what it wrote is on disk.
    for (let attempt = 1; attempt <= 2 && !result; attempt++) {
      result = await agent(buildPrompt(lane, chunks[i], done, i === chunks.length - 1), {
        label: `build:${lane.name} ${i + 1}/${chunks.length}${attempt > 1 ? ' again' : ''}`,
        phase: 'Build',
        model: 'sonnet',
        schema: BUILD_SCHEMA,
      })
      if (!result) log(`${lane.name}: builder ${i + 1} of ${chunks.length} did not return (attempt ${attempt}).`)
    }
    if (!result) {
      return { done, files: [...files], questions, gate, stopped: `builder ${i + 1} did not return, twice` }
    }
    done.push(...result.slices)
    result.files.forEach(f => files.add(f))
    questions.push(...result.questions)
    gate = result.gate
    if (result.revision) revision = result.revision.trim()
    const notGreen = result.slices.filter(s => !s.green)
    // A slice left undone while the gate passes is a slice blocked on a question (the contract
    // lacks something): it is reported, and the lane and those waiting on it go on.
    if (notGreen.length) log(`${lane.name}: builder ${i + 1} left ${notGreen.length} slice(s) not green: ${notGreen.map(s => s.slice.slice(0, 60)).join(' | ')}`)
    if (!result.gate.passed || result.gate.warnings) {
      log(`${lane.name}: builder ${i + 1}'s gate passed=${result.gate.passed}, warnings=${result.gate.warnings}; later slices are not started.`)
      return { done, files: [...files], questions, gate, stopped: 'the gate did not pass clean' }
    }
  }
  if (!revision) log(`${lane.name}: built and gated, but its builder returned no revision; the review reads its uncommitted changes.`)
  return { done, files: [...files], questions, gate, revision, stopped: null }
}

async function review(built, lane) {
  // A lane that did not finish building is not reviewed: what is missing is already known.
  // args.review === false: a run with no per-lane review, only the red-team pass at the end.
  if (built.stopped || !built.files.length || wave.review === false) return { ...built, findings: [], reviewed: false }
  const report = await agent(reviewPrompt(lane, built), {
    label: `review:${lane.name}`,
    phase: 'Review',
    model: 'opus',
    schema: FINDINGS_SCHEMA,
  })
  if (!report) {
    log(`${lane.name}: the reviewer did not return; the lane goes on unreviewed.`)
    return { ...built, findings: [], reviewed: false }
  }
  return { ...built, findings: report.findings, reviewed: true }
}

async function fix(reviewed, lane) {
  const base = {
    lane: lane.name,
    stopped: reviewed.stopped,
    slices: reviewed.done,
    files: reviewed.files,
    revision: reviewed.revision || null,
    fix_revision: null,
    reviewed: reviewed.reviewed,
    findings: reviewed.findings.length,
  }
  if (!reviewed.findings.length) {
    return { ...base, questions: reviewed.questions, gate: reviewed.gate, fixed: [], not_fixed: [] }
  }
  const result = await agent(fixPrompt(lane, reviewed.findings), {
    label: `fix:${lane.name}`,
    phase: 'Fix',
    model: 'sonnet',
    schema: FIX_SCHEMA,
  })
  if (!result) {
    log(`${lane.name}: the fixer did not return; ${reviewed.findings.length} finding(s) are reported unfixed.`)
    return {
      ...base, questions: reviewed.questions, gate: reviewed.gate, fixed: [],
      not_fixed: reviewed.findings.map(f => ({ summary: `${f.file}:${f.line} ${f.summary}`, why: 'the fixer did not return' })),
    }
  }
  return {
    ...base,
    fix_revision: result.revision ? result.revision.trim() : null,
    questions: [...reviewed.questions, ...result.questions],
    gate: result.gate,
    fixed: result.fixed,
    not_fixed: result.not_fixed,
  }
}

const clean = result => result && !result.stopped && result.gate && result.gate.passed && !result.gate.warnings

const runs = new Map()
function run(lane) {
  if (!runs.has(lane.name)) {
    runs.set(lane.name, (async () => {
      const after = lane.after || []
      const deps = await Promise.all(after.map(dep => run(byName.get(dep))))
      const bad = after.filter((dep, i) => !clean(deps[i]))
      if (bad.length) {
        log(`${lane.name}: not started, because ${bad.join(', ')} did not finish clean.`)
        return {
          lane: lane.name, stopped: `not started: waiting on ${bad.join(', ')}`, slices: [], files: [],
          reviewed: false, findings: 0, questions: [], gate: null, fixed: [], not_fixed: [],
        }
      }
      const built = await build(lane)
      const reviewed = await review(built, lane)
      return fix(reviewed, lane)
    })().catch(error => {
      log(`${lane.name}: ended in an error: ${error && error.message ? error.message : String(error)}`)
      return null
    }))
  }
  return runs.get(lane.name)
}

const results = await Promise.all(lanes.map(lane => run(lane)))

const dropped = lanes.filter((_, i) => !results[i]).map(l => l.name)
if (dropped.length) log(`Lanes that ended in an error and returned nothing: ${dropped.join(', ')}.`)

// One pass over everything built, by one agent. Its findings are reported and nothing acts on them.
const RED_TEAM_SCHEMA = {
  type: 'object',
  properties: {
    verdict: { type: 'string' },
    findings: FINDINGS_SCHEMA.properties.findings,
    not_covered: { type: 'string' },
  },
  required: ['verdict', 'findings', 'not_covered'],
}
let redTeam = null
if (wave.base) {
  const unfinished = results.filter(r => !r || r.stopped).length
  redTeam = await agent([
    `You are the one red-team reviewer of a whole rebuild. Read only: do not edit any file, do not run the build or the tests, do not start any program. Work inside ${DIR}.`,
    `Everything built is the diff from the revision ${wave.base} (the build contract's own revision) to the working copy. See its outline with: jj diff --from ${wave.base} --to @ --stat   and read it with: jj diff --from ${wave.base} --to @ (give paths to read it a crate at a time). The lanes' revisions are listed by: jj log -r '${wave.base}::@'`,
    `The build contract is ${SPEC} and the modules and what may talk to what are in .fleet/docs/architecture/architecture.ts. Read both first: here they are what you judge against.`,
    NOTES ? `Repo facts:\n${NOTES}` : '',
    unfinished ? `${unfinished} of ${lanes.length} lanes did not finish, so parts of the contract are not built. Say which in "not_covered"; do not report each missing behaviour as a finding.` : '',
    (wave.review === false ? 'No lane has been reviewed by itself: this is the only review.' : 'Each lane has already been reviewed by itself.') + ' Look for what a lane-by-lane review cannot see: where two crates disagree about a shared type or about who does what; a rule of the contract that no crate upholds or that two uphold differently; a path by which data is lost, half-written or duplicated across a crate edge, a restart or a cancel; state the screen shows that does not come from the store; a module that reports progress or knows something the architecture says it must never know; a second pathway for a behaviour that should have one; a test that would pass with the behaviour broken.',
    `Answer these as well, in order:\n${QUESTIONS.map((q, i) => `${i + 1}. ${q}`).join('\n')}`,
    'A finding needs a file, a line, a one-sentence statement of the defect, and a scenario: the concrete inputs or sequence of events and the wrong result that follows. Report nothing you have not traced in the code, and no style or wishes. In "verdict", say in a few plain sentences whether this is fit to be tried live by its owner and what stands in the way. In "not_covered", say what you did not read.',
  ].filter(Boolean).join('\n\n'), { label: 'red-team: the whole rebuild', phase: 'Red team', model: 'opus', schema: RED_TEAM_SCHEMA })
  if (!redTeam) log('The red-team pass did not return.')
}

return { ran: true, wave: wave.wave || null, lanes: results.filter(Boolean), dropped, red_team: redTeam }
