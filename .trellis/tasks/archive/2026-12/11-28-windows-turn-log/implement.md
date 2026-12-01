# Implementation and verification

1. Enable the native file destination and add the bounded producer and typed events in core.
2. Attach the trace to the local turn, carry it through the checkpoint and Claude worker, and record Stop with the original turn identity.
3. Verify the native file from isolated Windows tests. Hold a Git filter and a Claude reply open and inspect the log before releasing them. Verify session isolation, ordered phases, absence of prompt or reply text, and existing Stop behavior.
4. Document the path, rotation and interpretations. Run focused Windows tests, formatting, and PR CI.
