# Local turn diagnostics

Give each locally owned turn a fresh identifier at submission and retain it on the turn lease. The UI, runtime and Claude transport can then report independent observations against one turn even when a second chat is active. Record immediately before each blocking phase and after completion, including the checkpoint gate, capture, process setup, and actual prompt write. Distinguish CLI protocol traffic from assistant output.

The core crate owns a closed set of diagnostic events. Record only phase, time, elapsed time, numeric identifiers, provider type, disposition and bounded metadata. Record Stop at the UI and terminal outcomes at their source. The native app owns the bounded, rotating file and its asynchronous writer. Slow storage can drop events. Record event time at the caller, and keep the existing macOS logging behavior.

An acknowledged write is evidence of delivery to local stdin. A reply from the model or upstream service needs separate evidence. Diagnostic records may be incomplete after abrupt exit or under load.
