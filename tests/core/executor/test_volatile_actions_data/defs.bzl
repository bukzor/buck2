# Copyright (c) Meta Platforms, Inc. and affiliates.
#
# This source code is dual-licensed under either the MIT license found in the
# LICENSE-MIT file in the root directory of this source tree or the Apache
# License, Version 2.0 found in the LICENSE-APACHE file in the root directory
# of this source tree. You may select, at your option, one of the
# above-listed licenses.

# Every script here appends its name to `ran`, which is in a directory that the project ignores, as
# is `value`, so Buck2 knows of neither.

def _probe_impl(ctx):
    out = ctx.actions.declare_output("out", has_content_based_path = False)
    script = """
import pathlib, socket, sys

out, dep_file, port = sys.argv[1:4]
with open("ignored/ran", "a") as ran:
    ran.write("probe\\n")
pathlib.Path(out).write_text(pathlib.Path("ignored/value").read_text())
if dep_file:
    pathlib.Path(dep_file).touch()
if port:
    with socket.create_connection(("127.0.0.1", int(port))) as gate:
        gate.recv(1)
"""
    args = cmd_args("python3", "-c", script, out.as_output())
    dep_files = {}
    if ctx.attrs.dep_file:
        tag = ctx.actions.artifact_tag()
        dep_file = ctx.actions.declare_output("dep_file", has_content_based_path = False)
        dep_files["unused"] = tag
        args.add(tag.tag_artifacts(dep_file.as_output()))
    else:
        args.add("")
    args.add(ctx.attrs.port or "")
    ctx.actions.run(
        args,
        category = "probe",
        dep_files = dep_files,
        local_only = True,
        volatile = True,
    )
    return [DefaultInfo(default_output = out)]

probe = rule(
    impl = _probe_impl,
    attrs = {
        "dep_file": attrs.bool(default = False),
        "port": attrs.option(attrs.string(), default = None),
    },
)

def _copy_impl(ctx):
    out = ctx.actions.declare_output("out", has_content_based_path = False)
    ctx.actions.run(
        ["sh", "-c", 'echo copy >> ignored/ran && cp "$1" "$2"', "copy", ctx.attrs.src, out.as_output()],
        category = "copy",
        local_only = True,
    )
    return [DefaultInfo(default_output = out)]

copy = rule(
    impl = _copy_impl,
    attrs = {
        "src": attrs.source(),
    },
)

def _nested_build_impl(ctx):
    out = ctx.actions.declare_output("out", has_content_based_path = False)
    buck2_path_config = "test.buck2_path={}".format(ctx.attrs.buck2_path)
    ctx.actions.run(
        cmd_args(
            ctx.attrs.buck2_path,
            "build",
            "root//:copy",
            "-c",
            buck2_path_config,
            "--out",
            out.as_output(),
            hidden = ctx.attrs.src,
        ),
        category = "nested",
        # The user version is part of what a daemon must match.
        env = {"SANDCASTLE_ID": ""},
        local_only = True,
    )
    return [DefaultInfo(default_output = out)]

nested_build = rule(
    impl = _nested_build_impl,
    attrs = {
        "buck2_path": attrs.option(attrs.string(), default = None),
        "src": attrs.source(),
    },
)
