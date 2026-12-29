// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Script, console2} from "forge-std/Script.sol";
import {Create2} from "@openzeppelin/contracts/utils/Create2.sol";
import {SweepFactory} from "../src/SweepFactory.sol";

/// @title PredictFactory
/// @notice Prints the two ceremony values the contracts repo
///         deploy script requires before it will run:
///         EXPECTED_INIT_CODE_HASH (the factory's own getter, read
///         from a simulated deployment) and EXPECTED_FACTORY_ADDRESS
///         (the CREATE2 prediction through the fixed Foundry
///         deterministic deployer proxy, the same formula and the
///         same deployer constant as `Deploy.s.sol`). Simulation
///         only: this script is never broadcast.
/// @dev Environment: FEE_COLLECTOR, PINNED_TOKEN, PINNED_DECIMALS,
///      DEPLOY_SALT (optional, defaults to 1 like Deploy.s.sol).
contract PredictFactory is Script {
    address internal constant CREATE2_DEPLOYER = 0x4e59b44847b379578588920cA78FbF26c0B4956C;

    function run() external {
        address collector = vm.envAddress("FEE_COLLECTOR");
        address token = vm.envAddress("PINNED_TOKEN");
        uint8 decimals = uint8(vm.envUint("PINNED_DECIMALS"));
        bytes32 salt = vm.envOr("DEPLOY_SALT", bytes32(uint256(1)));

        SweepFactory probe = new SweepFactory(collector, token, decimals);
        bytes memory initCode = abi.encodePacked(
            type(SweepFactory).creationCode, abi.encode(collector, token, decimals)
        );
        address predicted = Create2.computeAddress(salt, keccak256(initCode), CREATE2_DEPLOYER);

        console2.log("EXPECTED_INIT_CODE_HASH:");
        console2.logBytes32(probe.INIT_CODE_HASH());
        console2.log("EXPECTED_FACTORY_ADDRESS:", predicted);
    }
}
