// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

/// @title ForkMockERC20
/// @notice LOCAL-FORK-ONLY stand-in stablecoin for the mainnet-shape
///         cycle proof (`scripts/mainnet/fork_cycle.sh`). It is not
///         USDC, not USDT, holds no value, and must never be pinned
///         by a production factory. It exists so the full cycle
///         (deploy factory, predict deposit, pay, sweep, exact
///         split) can run on a local Anvil fork whose chain id is a
///         mainnet shape (8453 / 56), where the testnet mock from
///         the contracts repo refuses to deploy. Minting is open
///         because the contract only ever exists on a throwaway
///         local fork controlled by the operator running the proof.
contract ForkMockERC20 {
    string public constant name = "SweepRoute Fork Mock";
    string public constant symbol = "forkUSD";
    uint8 private immutable _decimals;
    uint256 public totalSupply;
    mapping(address => uint256) public balanceOf;
    mapping(address => mapping(address => uint256)) public allowance;

    event Transfer(address indexed from, address indexed to, uint256 amount);
    event Approval(address indexed owner, address indexed spender, uint256 amount);

    constructor(uint8 decimals_) {
        _decimals = decimals_;
    }

    function decimals() external view returns (uint8) {
        return _decimals;
    }

    function mint(address to, uint256 amount) external {
        totalSupply += amount;
        balanceOf[to] += amount;
        emit Transfer(address(0), to, amount);
    }

    function transfer(address to, uint256 amount) external returns (bool) {
        _move(msg.sender, to, amount);
        return true;
    }

    function approve(address spender, uint256 amount) external returns (bool) {
        allowance[msg.sender][spender] = amount;
        emit Approval(msg.sender, spender, amount);
        return true;
    }

    function transferFrom(address from, address to, uint256 amount) external returns (bool) {
        uint256 allowed = allowance[from][msg.sender];
        if (allowed != type(uint256).max) {
            require(allowed >= amount, "allowance");
            allowance[from][msg.sender] = allowed - amount;
        }
        _move(from, to, amount);
        return true;
    }

    function _move(address from, address to, uint256 amount) internal {
        require(balanceOf[from] >= amount, "balance");
        balanceOf[from] -= amount;
        balanceOf[to] += amount;
        emit Transfer(from, to, amount);
    }
}
