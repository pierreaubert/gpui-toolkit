(* Wolfram cross-checks: independent oracles for mathematical constants
   asserted by Rust regression tests in this workspace.

   Run with:  just qa-wolfram
   (or:       bash scripts/qa_wolfram_check.sh
              wolframscript -file qa/numeric/wolfram_cross_checks.wls)

   Each CHECK verifies, from first principles in Wolfram Language, a
   constant or identity that a Rust test relies on, so the Rust tests do
   not merely re-assert the implementation's own arithmetic:

     CHECK name                    Rust test(s) it backs
     ---------------------------   ----------------------------------------
     wolfram_ulp_absorption        gpui-scene3d legend nice_ticks tests,
                                   gpui-d3rs gpu3d linear tick test,
                                   gpui-d3rs array nice_bin_edges test
     wolfram_lcg_zero_seed         gpui-d3rs random zero-draw test
     wolfram_lcg_seed_derivation   (independent re-derivation of the seed)
     wolfram_tpmt_half             gpui-d3rs ease test_exp_and_elastic_match_d3_tpmt
     wolfram_tpmt_endpoints        (same)
     wolfram_elastic_half          (same)
     wolfram_poisson_tolerance     gpui-d3rs random Poisson large-lambda test
     wolfram_binary_1005           gpui-d3rs format JS-rounding tests
     wolfram_binary_exact_ties     (same)
     wolfram_tick_steps            gpui-d3rs array tick_step tests/probes
     wolfram_clip_volume           gpui-dataset-transformation clip probes
                                   (unit-cube volume under x+y+z <= 6/5)

   Exit code is 0 only if every CHECK passes. WolframScript is not
   required to build or test the Rust workspace; scripts/qa_wolfram_check.sh
   skips this suite when wolframscript is not installed (set
   QA_REQUIRE_WOLFRAM=1 to make a missing WolframScript a failure). *)

$WolframCheckFailures = 0;
$WolframCheckTotal = 0;
wolframCheck[name_, ok_, detail_] := (
  $WolframCheckTotal++;
  If[TrueQ[ok],
    Print["CHECK ", name, " PASS ", detail],
    $WolframCheckFailures++;
    Print["CHECK ", name, " FAIL ", detail]
  ]
);

(* ------------------------------------------------------------------ *)
(* 1. Tick-step absorption below one ulp.                             *)
(*    2^53 < 10^16 < 2^54, so ulp(10^16) = 2 in binary64 and adding   *)
(*    a 1/2 step never changes the value: an accumulating tick loop   *)
(*    `value += step` cannot terminate on [10^16, 10^16 + 2].         *)
Module[{wcX = 1.*10^16},
  wolframCheck["wolfram_ulp_absorption",
    (wcX + 0.5 == wcX) && 2^53 < 10^16 < 2^54,
    "1e16+0.5==1e16 (ulp(1e16)=2 since 2^53<1e16<2^54)"]
];

(* ------------------------------------------------------------------ *)
(* 2. LCG zero-draw seed (gpui-d3rs random): the seed whose first      *)
(*    transition lands on state 0, making next_f64() exactly 0.0.     *)
(*    A and C are the LcgRng constants in crates/gpui-d3rs/src/       *)
(*    random/mod.rs; next_f64 uses (state >> 11) / 2^53.              *)
Module[{wcA = 6364136223846793005, wcC = 1442695040888963407,
        wcSeed = 11066951453180645397, wcNext},
  wcNext = Mod[wcSeed*wcA + wcC, 2^64];
  wolframCheck["wolfram_lcg_zero_seed",
    wcNext < 2^11 && Quotient[wcNext, 2^11] == 0,
    "nextState=" <> ToString[wcNext] <> " so (state>>11)=0"];
  wolframCheck["wolfram_lcg_seed_derivation",
    Mod[-wcC*PowerMod[wcA, -1, 2^64], 2^64] == wcSeed,
    "Mod[-C * PowerMod[A, -1, 2^64], 2^64] = " <> ToString[wcSeed]]
];

(* ------------------------------------------------------------------ *)
(* 3. d3-ease tpmt normalization:                                      *)
(*    tpmt(x) = (2^(-10x) - 2^-10) / (1 - 2^-10), so tpmt(1/2) = 1/33 *)
(*    exactly (the unnormalized 2^(10t-10) curve would give 1/32).    *)
Module[{wcTpmt},
  wcTpmt[x_] := (2^(-10 x) - 2^(-10))/(1 - 2^(-10));
  wolframCheck["wolfram_tpmt_half",
    wcTpmt[1/2] == 1/33,
    "tpmt(1/2)=1/33 ~ " <> ToString[N[1/33, 17]]];
  wolframCheck["wolfram_tpmt_endpoints",
    wcTpmt[0] == 1 && wcTpmt[1] == 0,
    "tpmt(0)=1, tpmt(1)=0"];

  (* 4. d3 elastic at t=1/2 with defaults a=1, period=3/10: s/p = Pi/2
        and (1/2)/p = 10 Pi/3, so Sin[(s + 1/2)/p] = Cos[10 Pi/3] = -1/2,
        giving elasticOut(1/2) = 1 + (1/33)/2 = 67/66 and
        elasticIn(1/2) = -1/66, in exact arithmetic. *)
  Module[{wcP = (3/10)/(2 Pi), wcS, wcOut, wcIn},
    wcS = ArcSin[1]*wcP;
    wcOut = 1 - wcTpmt[1/2]*Sin[(1/2 + wcS)/wcP];
    wcIn = wcTpmt[1/2]*Sin[(wcS + 1/2)/wcP];
    wolframCheck["wolfram_elastic_half",
      wcOut == 67/66 && wcIn == -1/66,
      "elasticOut(1/2)=67/66 ~ " <> ToString[N[67/66, 17]] <>
      ", elasticIn(1/2)=-1/66 ~ " <> ToString[N[-1/66, 17]]]
  ]
];

(* ------------------------------------------------------------------ *)
(* 5. Poisson regression tolerance: the Rust test asserts the mean of  *)
(*    n=512 Poisson(1000) samples lies within 12 of 1000. The sum is  *)
(*    Poisson(512000); evaluate the two-sided tail in arbitrary      *)
(*    precision (machine CDF loses the upper tail to cancellation:   *)
(*    1 - CDF ~ 5*10^-18 is below machine epsilon near 1).           *)
Module[{wcLo = 512*(1000 - 12), wcHi = 512*(1000 + 12), wcProb},
  wcProb = N[1 - CDF[PoissonDistribution[512000], wcHi]
             + CDF[PoissonDistribution[512000], wcLo - 1], 6];
  wolframCheck["wolfram_poisson_tolerance",
    wcProb < 10^-9,
    "P(|mean-1000|>12, n=512) = " <> ToString[wcProb, InputForm]]
];

(* ------------------------------------------------------------------ *)
(* 6. Exact binary64 values behind the JS toFixed tie tests: 1.005 is *)
(*    stored strictly below 1005/1000 (so toFixed(2) = "1.00"),       *)
(*    while 5/2 and 1/8 are exact (true ties, which JS rounds up).    *)
Module[{wcExact1005},
  wcExact1005 = Rationalize[SetPrecision[N[1005/1000, MachinePrecision], 30], 0];
  wolframCheck["wolfram_binary_1005",
    wcExact1005 < 1005/1000,
    "f64(1.005) = " <> ToString[N[wcExact1005, 20]] <> " < 1.005"];
  wolframCheck["wolfram_binary_exact_ties",
    Rationalize[SetPrecision[N[5/2, MachinePrecision], 30], 0] == 5/2 &&
    Rationalize[SetPrecision[N[1/8, MachinePrecision], 30], 0] == 1/8,
    "f64(5/2)=5/2 and f64(1/8)=1/8 exactly"]
];

(* ------------------------------------------------------------------ *)
(* 7. Wilkinson/d3 tickStep thresholds (Sqrt[2], Sqrt[10], Sqrt[50])  *)
(*    reproduce the step choices asserted for the Rust tick code.     *)
Module[{wcTickStep},
  wcTickStep[start_, stop_, count_] := Module[
    {step0 = Abs[stop - start]/count, power, e},
    power = Floor[Log10[N[step0]]]; e = N[step0/10^power];
    Which[e >= Sqrt[50], 10^(power + 1), e >= Sqrt[10], 5*10^power,
          e >= Sqrt[2], 2*10^power, True, 10^power]];
  wolframCheck["wolfram_tick_steps",
    {wcTickStep[0, 1, 10], wcTickStep[0, 100, 5],
     wcTickStep[11/100, 89/100, 5], wcTickStep[0, 10, 3]} == {1/10, 20, 1/5, 5},
    "steps {1/10, 20, 1/5, 5} for (0,1,10), (0,100,5), (0.11,0.89,5), (0,10,3)"]
];

(* ------------------------------------------------------------------ *)
(* 8. Half-space clip volume in the unit cube, x+y+z <= 6/5: both the *)
(*    closed form (s^3 - 3(s-1)^3)/6 at s=6/5 and direct integration *)
(*    give 71/250 = 0.284 exactly.                                    *)
Module[{wcS = 6/5, wcVol, wcVolInt},
  wcVol = (wcS^3 - 3 (wcS - 1)^3)/6;
  wcVolInt = Integrate[Boole[xx + yy + zz <= 6/5],
    {xx, 0, 1}, {yy, 0, 1}, {zz, 0, 1}];
  wolframCheck["wolfram_clip_volume",
    wcVol == 71/250 && wcVolInt == 71/250,
    "formula=" <> ToString[wcVol, InputForm] <>
    ", integral=" <> ToString[wcVolInt, InputForm]]
];

Print["WOLFRAM-CROSS-CHECKS: ",
  ToString[$WolframCheckTotal - $WolframCheckFailures], "/",
  ToString[$WolframCheckTotal], " passed"];
If[$WolframCheckFailures > 0, Exit[1], Exit[0]];
