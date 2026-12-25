@0xc1f630a51e729b8d;
struct Candidate {
  label @0 :Text;
  text @1 :Text;
  comment @2 :Text;
  label16 @3 :List(UInt16);
  text16 @4 :List(UInt16);
  comment16 @5 :List(UInt16);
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
  text16 @15 :List(UInt16);
  commit16 @16 :List(UInt16);
  textEncoding @17 :UInt32;
  capabilities @18 :UInt64;
  chunkOffset @19 :UInt32;
  finalChunk @20 :Bool;
}
