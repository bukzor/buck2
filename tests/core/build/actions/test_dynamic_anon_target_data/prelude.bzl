# Copyright (c) Meta Platforms, Inc. and affiliates.
#
# This source code is dual-licensed under either the MIT license found in the
# LICENSE-MIT file in the root directory of this source tree or the Apache
# License, Version 2.0 found in the LICENSE-APACHE file in the root directory
# of this source tree. You may select, at your option, one of the
# above-listed licenses.

MadeInfo = provider(fields = {"out": Artifact})

# If set, `slow` is never done, and this file is made just before the dynamic action asks for it.
_MARKER = read_root_config("test", "marker", "")

def _spin():
    for _ in range(2147483647):
        for _ in range(2147483647):
            pass

def _made_impl(ctx: AnalysisContext) -> list[Provider]:
    if ctx.attrs.text == "bad":
        fail("this one cannot be made")
    if ctx.attrs.text == "slow" and _MARKER:
        _spin()
    out = ctx.actions.declare_output("out", has_content_based_path = False)
    ctx.actions.write(out, ctx.attrs.text + "\n")

    # An action that is not a `write`, so that it shows in the events with its own category.
    copy = ctx.actions.declare_output("copy", has_content_based_path = False)
    ctx.actions.run(["cp", out, copy.as_output()], category = "make")
    return [DefaultInfo(default_output = copy), MadeInfo(out = copy)]

_made = anon_rule(
    impl = _made_impl,
    attrs = {"text": attrs.string()},
    artifact_promise_mappings = {"out": lambda providers: providers[MadeInfo].out},
)

def _link(actions, out, inputs):
    actions.run(["sh", "-c", 'out=$1; shift; cat "$@" > "$out"', "--", out, inputs], category = "link")

def _by_artifact_impl(actions: AnalysisActions, found: ArtifactValue, out: OutputArtifact):
    _link(actions, out, [
        actions.anon_target(_made, {"text": text}).artifact("out")
        for text in found.read_string().split()
    ])
    return []

def _by_map_impl(actions: AnalysisActions, found: ArtifactValue, out: OutputArtifact):
    def link(made):
        _link(actions, out, [providers[MadeInfo].out for providers in made])
        return []

    return actions.anon_targets([
        (_made, {"text": text})
        for text in found.read_string().split()
    ]).promise.map(link)

def _by_nested_map_impl(actions: AnalysisActions, found: ArtifactValue, out: OutputArtifact):
    texts = found.read_string().split()

    def make_rest(first):
        def link(rest):
            _link(actions, out, [providers[MadeInfo].out for providers in [first] + list(rest)])
            return []

        return actions.anon_targets([(_made, {"text": text}) for text in texts[1:]]).promise.map(link)

    return actions.anon_target(_made, {"text": texts[0]}).promise.map(make_rest)

def _unused_impl(actions: AnalysisActions, found: ArtifactValue, out: OutputArtifact):
    texts = found.read_string().split()
    for text in texts:
        actions.anon_target(_made, {"text": text})
    actions.write(out, "".join([text + "\n" for text in texts]))
    return []

_attrs = {"found": dynattrs.artifact_value(), "out": dynattrs.output()}
_by_artifact = dynamic_actions(impl = _by_artifact_impl, attrs = _attrs)
_by_map = dynamic_actions(impl = _by_map_impl, attrs = _attrs)
_by_nested_map = dynamic_actions(impl = _by_nested_map_impl, attrs = _attrs)
_unused = dynamic_actions(impl = _unused_impl, attrs = _attrs)

def _link_impl(ctx: AnalysisContext) -> list[Provider]:
    if _MARKER:
        found = ctx.actions.declare_output("found", has_content_based_path = False)
        ctx.actions.run(
            ["sh", "-c", 'echo "$1" > "$2" && touch "$3"', "--", ctx.attrs.wanted, found.as_output(), _MARKER],
            category = "find",
        )
    else:
        found = ctx.actions.write("found", ctx.attrs.wanted, has_content_based_path = False)
    out = ctx.actions.declare_output("out", has_content_based_path = False)
    if ctx.attrs.how == "old":
        def f(ctx, artifacts, outputs):
            _by_artifact_impl(ctx.actions, artifacts[found], outputs[out].as_output())

        ctx.actions.dynamic_output(dynamic = [found], inputs = [], outputs = [out.as_output()], f = f)
    else:
        dynamic = {
            "artifact": _by_artifact,
            "map": _by_map,
            "nested_map": _by_nested_map,
            "unused": _unused,
        }[ctx.attrs.how]
        ctx.actions.dynamic_output_new(dynamic(found = found, out = out.as_output()))
    return [DefaultInfo(default_output = out)]

link = rule(
    impl = _link_impl,
    attrs = {"how": attrs.string(), "wanted": attrs.string(default = "one two")},
)

def _follow_impl(actions: AnalysisActions, found: ArtifactValue, out: OutputArtifact):
    here, there = found.read_string().split()
    target = actions.anon_target(_step, {"here": there, "there": here})
    actions.copy_file(out, target.artifact("out"))
    return []

_follow = dynamic_actions(impl = _follow_impl, attrs = _attrs)

def _step_impl(ctx: AnalysisContext) -> list[Provider]:
    found = ctx.actions.write("found", [ctx.attrs.here, ctx.attrs.there], has_content_based_path = False)
    out = ctx.actions.declare_output("out", has_content_based_path = False)
    ctx.actions.dynamic_output_new(_follow(found = found, out = out.as_output()))
    return [DefaultInfo(default_output = out), MadeInfo(out = out)]

_step = anon_rule(
    impl = _step_impl,
    attrs = {"here": attrs.string(), "there": attrs.string()},
    artifact_promise_mappings = {"out": lambda providers: providers[MadeInfo].out},
)

def _cycle_impl(ctx: AnalysisContext) -> list[Provider]:
    target = ctx.actions.anon_target(_step, {"here": "a", "there": "b"})
    return [DefaultInfo(default_output = target.artifact("out"))]

cycle = rule(impl = _cycle_impl, attrs = {})
