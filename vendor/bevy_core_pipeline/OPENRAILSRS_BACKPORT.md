# OIT pipeline reuse

Base: published `bevy_core_pipeline 0.20.1`, upstream Bevy commit
`a0577b5c6a7b208719dd761c5c6a7a539e472a97`. Original license files are retained.
Only `src/oit/resolve/mod.rs` changes executable code.

The upstream system remembered only the last key/ID per camera entity. Returning
to an earlier configuration or replacing a camera queued the same descriptor
again, while PipelineCache retained its previous pipelines. The local system
caches by target format, maximum sorted-fragment count and depth-prepass state:
the complete varying inputs to the existing descriptor specialization.

Three CPU regressions cover configuration round trips, camera replacement and
separation of every key parameter. They exercise the production cache helper;
rendered camera/route transitions and process memory have separate measurements.
The public PipelineCache API, shader handles, layouts and shader code are unchanged.
