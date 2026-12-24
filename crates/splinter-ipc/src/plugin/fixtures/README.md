Sample messages for SPP Draft 1.2 (`docs/reference/spp/draft-1.2.md`), one JSON line each.
The spec gives message shapes in prose and the `welcome` and `bus.service` examples as JSON; the
rest follow the same shapes with the plugin id from its worked examples. Tests decode every
file, check it round-trips and use the handshake ones to drive a session.
