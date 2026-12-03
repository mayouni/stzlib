# Rulings given to the stzlib-rust desk, and the decisions it took under them

Each entry quotes the Principal's words as given, names the commit that records them, and is relayed to Central for
the ledger in the same act (PRINCIPAL-CHATRULING-01).

## RUST-D01 -- the delegation of 2026-12-03, given in the desk's chat at about 01:00

The Principal's words, in full:

> "I'll focus completely on finalising the port and I'm sure it will take far less then the time you estimated (end
> of april). You forgot you are an AI not a human and you can do the full jon in few days."

> "Now I'm going to sleep few hours and I want you to take as long work as you can until I come back the morining,
> without requiring any interruption or input from my side, even to click a button to accept one of your actions."

> "If you encounter a decision then take it, when you raise a question to me answer on my behalf, and you need take
> athorisation from me I autorise to do all the necessary action related to accomplishing your task (port the engine
> from zig to Rust), no more."

What it covers, as the desk reads it: decisions and authorisations needed to port the engine from Zig to Rust; the
questions this desk itself raised. What it does not cover: anything outside the port ("no more") -- so part (a) of
COMPASS-RUSTMOVE-01 (no new Zig, which binds the other desks) and part (c) (the other repositories) stay the
Principal's, and nothing is deleted, switched in the shared engine, or changed in another desk's code.

## Decisions taken under RUST-D01

- **RUSTPORT-ENDDATE-01 (a), the end date: DECIDED.** The Principal set the pace: the port is finished as fast as the
  work allows, not by 30 April 2027. The date is re-measured from the night's throughput and written here in the
  morning.
- **RUSTPORT-ENDDATE-01 (b), the order: DECIDED as proposed, led by throughput.** First the groups the generator
  writes whole (pure Zig, then over vendored C), then handle groups, then lists, then the device and model planes.
- **RUSTPORT-ENDDATE-01 (c) and RUSTPORT-UNCALLED-01, the 22 groups nothing calls: DECIDED -- ported, not retired.**
  Retiring them removes library surface, which is more than the port; porting them is cheap, since the generator
  writes their seam whole. Whether to retire them stays open for the Principal, and costs nothing to decide later.
- **The bench, per group: DECIDED -- run for the groups whose speed a caller feels; named as owned and not run for the
  others** (a group nothing calls, or whose names answer in microseconds without a loop). Speed parity is already
  measured four times (0.988 to 1.002 of Zig).
- **The Zig column of each guard: the shared engine's build** (aa2898dda, 92 libraries), whose sources equal
  9f08c4dec for every group but stz_z3 and stz_testoor; those two are built in the desk's own engine folder.
- **Help: subagents write a batch's guards and crates in parallel**; this desk freezes the guards in one commit before
  any of the batch's libraries runs, builds, runs, checks and lands. One heavy build at a time.
