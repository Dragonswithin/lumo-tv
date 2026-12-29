# SPDX-License-Identifier: GPL-2.0-or-later
"""Reviewed main.rs files for offline Web tests, in order of transformation."""

# Each row pins the original source, the PCM cue version, and the result
# of adding the two-plane test to that cue version. Only the original
# source can supply the graphics command for the CPU menu comparison.
_CHAINS = (
    # Original graphics command
    (
        "8fc10cc348d9a164567e0e9401bce11a77d9f8b5fc339d4796c204d2446ac8b9",
        "1ba653d8b4507db0db068e6a8c1c6f6c95244d6e996b1604528f4506d66c470c",
        "f0486360fa4d69447e770415a5f141450c5c51f4038bfa29e907a2dbcc56b548",
    ),
    # Restart reporting and kernel protection
    (
        "3360d62b29e1e1c670d023f5476e2bf9f50512d9658f3c3f9413fd1e56a30b86",
        "00fc1634c268de0bfc8c57abff5b26fcffb5786e6c6f983fe2928db04d7e956f",
        "1aa04a6687e9463f35ece6b7204a349e2aa0d16507cd60b13c3820e04edcec83",
    ),
    # Software Update menu
    (
        "dca8d35e543d8b5c4cddeaa42bb930f76a03c42a0135fedb205c9231338aac99",
        "71f047e96d5a87518b3d57b72717091e22af93626531a60f452a7bc07920e161",
        "285a701befe86f492c1d379e4491629f0d4836149305355a4a00a4641ccbf57b",
    ),
    # Input lock settings at startup
    (
        "e952c29ed1303d37bbfc8d238e4641141b24461042fab34764be635489a285c5",
        "872c8998e402b5998d201202c2a83317c99e5d6da4894a7f7d78630a7615e5c3",
        "40fdb8903c5e175e47be77319dca144cf515cd27258596ddd7ceb207d9151981",
    ),
)

MAIN = tuple(source for source, _, _ in _CHAINS)
PCM = {source: cue for source, cue, _ in _CHAINS}
PLANES = {cue: dual for _, cue, dual in _CHAINS}
if len(PCM) != len(MAIN) or len(PLANES) != len(MAIN):
    raise ValueError("Duplicate main.rs source or PCM output")
