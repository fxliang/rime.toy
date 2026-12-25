@0x8d9b72e51af630c1;
struct Candidate {
  label @0 :Text;
  text @1 :Text;
  comment @2 :Text;
}
struct Frame {
  version @0 :UInt32;
  kind @1 :UInt32;
  session @2 :UInt64;
  seq @3 :UInt64;
  cancel @4 :UInt64;
  applied @5 :UInt64;
  revision @6 :UInt64;
  stream @7 :UInt64;
  key @8 :UInt32;
  modifiers @9 :UInt32;
  handled @10 :Bool;
  text @11 :Text;
  commit @12 :Text;
  candidates @13 :List(Candidate);
  cursor @14 :UInt32;
}
