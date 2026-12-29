// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Script, console2} from "forge-std/Script.sol";
import {SweepFactory} from "../src/SweepFactory.sol";
import {ForkMockERC20} from "../src/ForkMockERC20.sol";

/// @title ForkCycle
/// @notice Full mainnet-shape cycle proof on a LOCAL fork only:
///         deploy the factory pinned to a fork mock token, predict
///         the CREATE2 deposit address, pay exactly 10 units, sweep,
///         and assert the exact split (merchant 8.7 / operator 0.2 /
///         platform 1.1 at the $1 flat + 1% platform + 2% operator
///         terms). The runner (`scripts/mainnet/fork_cycle.sh`)
///         starts Anvil with a mainnet chain id (8453 or 56) and
///         passes the shape through the environment; this script
///         refuses any other chain id, so it can never run against
///         a live network by accident.
///
/// @dev Environment:
///        FORK_DECIMALS       6 (Base shape) or 18 (BSC shape)
///        EXPECTED_INIT_CODE_HASH  core pin the factory must match
///      Actors are the well-known public Anvil test addresses; the
///      platform collector address stands in for the platform Safe
///      (2-of-3) that will hold this role on mainnet day.
contract ForkCycle is Script {
    address internal constant PAYER = 0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266;
    address internal constant MERCHANT = 0x70997970C51812dc3A010C7d01b50e0d17dc79C8;
    address internal constant OPERATOR = 0x3C44CdDdB6a900fa2b585dd299e03d12FA4293BC;
    address internal constant PLATFORM = 0x90F79bf6EB2c4f870365E785982E1f101E93b906;

    function run() external {
        uint256 chainId = block.chainid;
        require(
            chainId == 8453 || chainId == 56,
            "ForkCycle: local mainnet-shape fork only (chain id 8453 or 56)"
        );
        uint8 decimals = uint8(vm.envUint("FORK_DECIMALS"));
        bytes32 expectedHash = vm.envBytes32("EXPECTED_INIT_CODE_HASH");
        uint256 scale = 10 ** uint256(decimals);
        uint256 gross = 10 * scale;
        uint256 platformFee = scale + gross / 100; // $1.00 flat + 1.00%
        uint256 operatorFee = (gross * 2) / 100; // 2.00%
        uint256 net = gross - platformFee - operatorFee;

        vm.startBroadcast(PAYER);
        ForkMockERC20 token = new ForkMockERC20(decimals);
        SweepFactory factory = new SweepFactory(PLATFORM, address(token), decimals);
        require(factory.INIT_CODE_HASH() == expectedHash, "ForkCycle: init code hash drift vs core pin");

        SweepFactory.DepositTerms memory terms = SweepFactory.DepositTerms({
            recipient: MERCHANT,
            operatorCollector: OPERATOR,
            orderId: keccak256("sweeproute-mainnet-fork-cycle-1"),
            token: address(token),
            expectedDecimals: decimals,
            flatFeeUsdMicros: 1_000_000,
            platformFeeBps: 100,
            operatorFeeBps: 200,
            minGrossAmount: gross
        });
        address forwarder = factory.computeAddress(terms);
        token.mint(PAYER, gross);
        token.transfer(forwarder, gross);
        require(token.balanceOf(forwarder) == gross, "ForkCycle: forwarder not funded");

        SweepFactory.SweepResult memory res =
            factory.sweep(SweepFactory.SweepItem({terms: terms, minNetAmount: 0}));
        vm.stopBroadcast();

        require(res.grossAmount == gross, "ForkCycle: gross mismatch");
        require(res.platformFee == platformFee, "ForkCycle: platform fee mismatch");
        require(res.operatorFee == operatorFee, "ForkCycle: operator fee mismatch");
        require(res.netAmount == net, "ForkCycle: net mismatch");
        require(token.balanceOf(MERCHANT) == net, "ForkCycle: merchant balance mismatch");
        require(token.balanceOf(OPERATOR) == operatorFee, "ForkCycle: operator balance mismatch");
        require(token.balanceOf(PLATFORM) == platformFee, "ForkCycle: platform balance mismatch");
        require(token.balanceOf(forwarder) == 0, "ForkCycle: forwarder not drained");

        console2.log("FORK CYCLE PASS chain_id:", chainId);
        console2.log("factory:", address(factory));
        console2.log("forwarder:", forwarder);
        console2.log("gross:", gross);
        console2.log("merchant_net:", net);
        console2.log("operator_fee:", operatorFee);
        console2.log("platform_fee:", platformFee);
    }
}
