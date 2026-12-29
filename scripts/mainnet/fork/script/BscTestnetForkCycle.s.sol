// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Script, console2} from "forge-std/Script.sol";
import {SweepFactory} from "../src/SweepFactory.sol";
import {ForkMockERC20} from "../src/ForkMockERC20.sol";

/// @title BscTestnetForkCycle
/// @notice Full BSC-testnet-shape cycle proof on a LOCAL fork only
///         (CONTRACTS.md C32): attaches to the SweepFactory that
///         the contracts repo's own Deploy.s.sol ceremony just
///         deployed through the CREATE2 deployer on a chain-97
///         Anvil, checks it landed with the rotation collector and
///         the pinned testnet token, pays exactly 10 units into
///         the predicted CREATE2 deposit address, sweeps, and
///         asserts the exact split (merchant 8.7 / operator 0.2 /
///         platform 1.1 at the $1 flat + 1% platform + 2% operator
///         terms). This script refuses any chain id other than 97,
///         so it can never run against a live network by accident.
///         The token is the fork mock etched at the pinned BSC
///         testnet USDT address by the runner; it holds no value.
///
/// @dev Environment:
///        FACTORY_ADDRESS          the ceremony-deployed factory
///        PINNED_TOKEN             etched fork mock (core pin)
///        EXPECTED_INIT_CODE_HASH  core pin the factory must match
///      Actors are the well-known public Anvil test addresses,
///      except the platform collector, which is the real BSC
///      testnet rotation collector the factory was deployed with.
contract BscTestnetForkCycle is Script {
    address internal constant PAYER = 0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266;
    address internal constant MERCHANT = 0x70997970C51812dc3A010C7d01b50e0d17dc79C8;
    address internal constant OPERATOR = 0x3C44CdDdB6a900fa2b585dd299e03d12FA4293BC;
    address internal constant ROTATION_COLLECTOR = 0xb6b04D70fde07C95182E6eFde50a8bFDb1ac7199;

    function run() external {
        require(block.chainid == 97, "BscTestnetForkCycle: local chain-97 fork only");
        address factoryAddress = vm.envAddress("FACTORY_ADDRESS");
        address tokenAddress = vm.envAddress("PINNED_TOKEN");
        bytes32 expectedHash = vm.envBytes32("EXPECTED_INIT_CODE_HASH");
        uint8 decimals = 18;
        uint256 scale = 10 ** uint256(decimals);
        uint256 gross = 10 * scale;
        uint256 platformFee = scale + gross / 100; // $1.00 flat + 1.00%
        uint256 operatorFee = (gross * 2) / 100; // 2.00%
        uint256 net = gross - platformFee - operatorFee;

        SweepFactory factory = SweepFactory(factoryAddress);
        require(factory.platformFeeCollector() == ROTATION_COLLECTOR, "cycle: collector is not the rotation pin");
        require(factory.pinnedToken() == tokenAddress, "cycle: pinned token mismatch");
        require(factory.pinnedDecimals() == decimals, "cycle: pinned decimals mismatch");
        require(factory.INIT_CODE_HASH() == expectedHash, "cycle: init code hash drift vs core pin");
        ForkMockERC20 token = ForkMockERC20(tokenAddress);

        SweepFactory.DepositTerms memory terms = SweepFactory.DepositTerms({
            recipient: MERCHANT,
            operatorCollector: OPERATOR,
            orderId: keccak256("sweeproute-bsc-testnet-fork-cycle-1"),
            token: tokenAddress,
            expectedDecimals: decimals,
            flatFeeUsdMicros: 1_000_000,
            platformFeeBps: 100,
            operatorFeeBps: 200,
            minGrossAmount: gross
        });
        address forwarder = factory.computeAddress(terms);

        vm.startBroadcast(PAYER);
        token.mint(PAYER, gross);
        token.transfer(forwarder, gross);
        require(token.balanceOf(forwarder) == gross, "cycle: forwarder not funded");
        SweepFactory.SweepResult memory res =
            factory.sweep(SweepFactory.SweepItem({terms: terms, minNetAmount: 0}));
        vm.stopBroadcast();

        require(res.grossAmount == gross, "cycle: gross mismatch");
        require(res.platformFee == platformFee, "cycle: platform fee mismatch");
        require(res.operatorFee == operatorFee, "cycle: operator fee mismatch");
        require(res.netAmount == net, "cycle: net mismatch");
        require(token.balanceOf(MERCHANT) == net, "cycle: merchant balance mismatch");
        require(token.balanceOf(OPERATOR) == operatorFee, "cycle: operator balance mismatch");
        require(token.balanceOf(ROTATION_COLLECTOR) == platformFee, "cycle: collector balance mismatch");
        require(token.balanceOf(forwarder) == 0, "cycle: forwarder not drained");

        console2.log("BSC TESTNET FORK CYCLE PASS chain_id:", block.chainid);
        console2.log("factory:", factoryAddress);
        console2.log("forwarder:", forwarder);
        console2.log("gross:", gross);
        console2.log("merchant_net:", net);
        console2.log("operator_fee:", operatorFee);
        console2.log("platform_fee:", platformFee);
    }
}
