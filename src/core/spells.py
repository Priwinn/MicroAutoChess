# from numba.experimental import jitclass
# from src.core.units import Unit
from constant_types import DamageType
from damage import Damage
from typing import *
from typing import TYPE_CHECKING
if TYPE_CHECKING:
    from units import Unit

class AbstractSpell:
    def __init__(self, name: str):
        self.name = name
        self.spell_delay: int = 2 # Delay before the spell is executed, in frames
        self.ranged: bool = False
        self.spell_power: float = 1.0  # Multiplier for spell effects based on caster's stats
        self.target: Optional['Unit'] = None
        self.target_position: Optional[tuple] = None
        self.projectile_animation: bool = False
        self.on_hit_animation: bool = False
    
    def prepare(self, source, board):
        """Prepare the spell for execution. Can be used to find the target of the spell."""
        raise NotImplementedError("Subclasses must implement this method")

    def execute(self, source, board, frame_number: int, crit_rate: float = 0.0, crit_dmg: float = 0.0, can_crit: bool = False, crit_roll: float = 0.0):
        """Execute the spell on the target unit."""
        raise NotImplementedError("Subclasses must implement this method")

    def __str__(self):
        return f"{self.name} Spell"

    def description(self) -> str:
        return "No description available."
    
    def round_reset(self):
        """Reset any spell-specific state if needed."""
        self.target = None
        self.target_position = None

    def projectile_render_callback(self, source, board) -> Optional[Dict[str, Any]]:
        """Callback for rendering projectile animation if applicable."""
        return None

    def on_hit_render_callback(self, source, board) -> Optional[Dict[str, Any]]:
        """Callback for rendering on-hit animation if applicable."""
        return None
    
    def update_level(self, new_level: int):
        """Update spell attributes based on the new level of the caster."""
        # This method can be overridden by specific spells to scale with caster level
        pass


class FireballSpell(AbstractSpell):
    def __init__(self):
        super().__init__("single_target_magic_damage_splash")
        self.ranged = True
        self.damage = 250
        self.range = 5
        self.spell_delay: int = 2  # Delay before the spell is executed, in frames
        

    def prepare(self, source, board):
        self.target = source.current_target
        if self.target is None:
            return False
        return True


    def execute(self, source, board, frame_number: int, crit_rate: float = 0.0, crit_dmg: float = 0.0, can_crit: bool = False, crit_roll: float = 0.0):
        """Execute the fireball spell. Deal damage to the target unit and  adjacent units take half damage."""

        if self.target and self.target.is_alive():
            damage = self.damage*source.base_stats.spell_power
            if can_crit and crit_roll < crit_rate:
                damage *= crit_dmg
            damage_obj = Damage(value=damage, crit=(can_crit and crit_roll < crit_rate), dmg_type=DamageType.MAGICAL, frame_number=frame_number)
            self.target.take_damage(damage_obj, source=source, spell_name=self.name)
            for adjacent in board.get_adjacent_cells(self.target.position):
                # TODO: deal with planned cells and movement
                # right now moving units are still in the original cell during spell execution
                if not adjacent.is_empty() and not adjacent.is_planned() \
                    and adjacent.unit.is_alive() and adjacent.unit != self.target and adjacent.unit.team == self.target.team:
                    damage_obj = Damage(value=damage/2, crit=(can_crit and crit_roll < crit_rate), dmg_type=DamageType.MAGICAL, frame_number=frame_number)
                    adjacent.unit.take_damage(damage_obj, source=source, spell_name=self.name)
        else:
            print(f"Target {self.target.unit_type.value} is already defeated.")

    def description(self) -> str:
        return f"Deals {int(self.damage * self.spell_power)} magical damage to a target and {int(self.damage/2 * self.spell_power)} damage to adjacent enemies."
    def projectile_render_callback(self, source, board):
        # Return a lightweight descriptor for visualizer to render a projectile
        return {
            'type': 'projectile',
            'id': 'single_target_magic_damage_splash',
            'color_hint': (200, 40, 40),
            'glow': True,
        }

    def on_hit_render_callback(self, source, board):
        # AoE on hit descriptor (hex radius 1)
        return {
            'type': 'aoe',
            'radius_hex': 1,
            'duration': 0.6,
            'color_hint': None,  # visualizer will prefer team color when provided
        }
    
    def update_level(self, new_level: int):
        self.damage = 250 + (new_level - 1) * 125  # Increase damage by 100 per level

class SpinSlashSpell(AbstractSpell):
    def __init__(self):
        super().__init__("adjacent_physical_damage")
        self.spell_delay: int = 2
        self.ranged = False
        self.damage = 100  # Base damage

    def prepare(self, source, board):
        self.target = source  # Target is self for area effect around the caster
        return True

    def execute(self, source, board, frame_number: int, crit_rate: float = 0.0, crit_dmg: float = 0.0, can_crit: bool = False, crit_roll: float = 0.0):
        """Execute the spin slash spell."""
        for cell in board.get_adjacent_cells(source.position):
            if not cell.is_empty() and not cell.is_planned() and cell.unit.team != source.team and cell.unit.is_alive():
                damage = self.damage * source.base_stats.spell_power
                if can_crit and crit_roll < crit_rate:
                    damage *= crit_dmg
                damage_obj = Damage(value=damage, crit=(can_crit and crit_roll < crit_rate), dmg_type=DamageType.PHYSICAL, frame_number=frame_number)
                cell.unit.take_damage(damage_obj, source=source, spell_name=self.name)

    def description(self) -> str:
        return f"Deals {int(self.damage * self.spell_power)} physical damage to all adjacent enemy units."

    def on_hit_render_callback(self, source, board) -> Optional[Dict[str, Any]]:
        # Spin slash also produces an AoE effect around caster
        return {
            'type': 'aoe',
            'radius_hex': 1,
            'duration': 0.45,
            'color_hint': None,
        }
    
    def update_level(self, new_level: int):
        self.damage = 100 + (new_level - 1) * 50  # Increase damage by 50 per level

class SelfHealSpell(AbstractSpell):
    def __init__(self):
        super().__init__("self_heal")
        self.spell_delay: int = 1
        self.ranged = False
        self.heal_amount = 100  # Base heal amount, can be modified by source's spell power

    def prepare(self, source, board):
        self.target = source
        return True

    def execute(self, source, board, frame_number: int, crit_rate: float = 0.0, crit_dmg: float = 0.0, can_crit: bool = False, crit_roll: float = 0.0):
        """Execute the heal spell."""
        if self.target.is_alive():
            heal_amount = self.heal_amount * source.base_stats.spell_power
            damage_obj = Damage(value=heal_amount, crit=False, frame_number=frame_number, heal=True)
            source.heal(damage_obj, source=source, spell_name=self.name)
            # print(f"{source.unit_type.value} casted {self.name} on {source.unit_type.value} for {heal_amount} health.")
        else:
            print(f"Target {self.target.unit_type.value} is already defeated.")

    def description(self) -> str:
        return f"Heals the caster for {int(self.heal_amount * self.spell_power)} health."
    
    def update_level(self, new_level: int):
        self.heal_amount = 100 + (new_level - 1) * 50  # Increase heal by 50 per level

class AssassinBlinkSpell(AbstractSpell):
    """Teleport the assassin to the weakest enemy unit within 2 cells (note range is l2, hexes is l1). Increase range each cast."""
    def __init__(self):
        super().__init__("blink_lowest_health_physical_damage")
        self.spell_delay: int = 3
        self.ranged = True
        self.range = 3  # Maximum distance to blink
        self.damage = 100  # Base damage

    def prepare(self, source, board):
        # Find the weakest enemy unit within range
        weakest_enemy = None
        weakest_health = float('inf')
        for cell in board.get_cells_in_l1_range(source.position, self.range):
            if not cell.is_empty() and not cell.is_planned() and cell.unit.team != source.team and cell.unit.is_alive():
                if cell.unit.current_health < weakest_health:
                    weakest_health = cell.unit.current_health
                    weakest_enemy = cell.unit
        self.target = weakest_enemy
        return weakest_enemy is not None

    def execute(self, source, board, frame_number: int, crit_rate: float = 0.0, crit_dmg: float = 0.0, can_crit: bool = False, crit_roll: float = 0.0):
        """Execute the blink spell."""


        if self.target and self.target.is_alive():
            # Move the assassin to the cell adjacent to the weakest enemy that is farthest to the source
            adjacent_positions = board.get_adjacent_positions(self.target.position)
            valid_positions = [pos for pos in adjacent_positions if ((board.get_cell(pos).is_empty() and not board.get_cell(pos).is_planned()) or pos == source.position)]
            # Find the farthest valid position to the source
            valid_positions.sort(key=lambda pos: board.l1_distance(source.position, pos), reverse=True)
            if valid_positions:
                board.move_unit(source.position, valid_positions[0])
            else:
                #Try within 2 range of weakest enemy
                valid_positions = board.get_positions_in_l1_range(self.target.position, 2)
                valid_positions = [pos for pos in valid_positions if ((board.get_cell(pos).is_empty() and not board.get_cell(pos).is_planned()) or pos == source.position)]
                valid_positions.sort(key=lambda pos: board.l1_distance(source.position, pos), reverse=True)
                if valid_positions:
                    board.move_unit(source.position, valid_positions[0])
            # Deal damage to the weakest enemy
            damage = self.damage * source.base_stats.spell_power
            damage_obj = Damage(value=damage, crit=False, dmg_type=DamageType.PHYSICAL, frame_number=frame_number)
            self.target.take_damage(damage_obj, source=source, spell_name=self.name)
            #Change source's target to the weakest enemy
            source.current_target = self.target
            
        # print(f"{source.unit_type.value} blinked to {weakest_enemy.unit_type.value}'s position at {weakest_enemy.position}.")
        self.range += 1  # Increase range for next blink
    
    def description(self) -> str:
        return f"Blinks to the weakest enemy within {self.range} cells and deals {int(self.damage * self.spell_power)} physical damage. Range increases by 1 each cast."

    def round_reset(self):
        """Reset any spell-specific state if needed."""
        super().round_reset()
        self.range = 3  # Reset range to initial value

    def update_level(self, new_level: int):
        self.damage = 100 + (new_level - 1) * 50  # Increase damage by 50 per level

class AttackSpeedBuffSpell(AbstractSpell):
    def __init__(self):
        super().__init__("self_attack_speed_buff")
        self.spell_delay: int = 1
        self.ranged = False
        self.buff_amount = 0.25  # 20% attack speed increase
        self.spell_power = 1.0  # This can be modified by the caster's stats

    def prepare(self, source, board):
        self.target = source
        return True

    def execute(self, source, board, frame_number: int, crit_rate: float = 0.0, crit_dmg: float = 0.0, can_crit: bool = False, crit_roll: float = 0.0):
        """Execute the attack speed buff spell."""
        if self.target.is_alive():
            source.buffs["attack_speed"] = source.buffs.get("attack_speed", 1.0) + self.buff_amount
            # print(f"{source.unit_type.value} casted {self.name} on {target.unit_type.value}, increasing attack speed from {original_attack_speed} to {target.base_stats.attack_speed}.")
        else:
            print(f"Target {self.target.unit_type.value} is already defeated.")

    def description(self) -> str:
        return f"Increases the caster's attack speed by {self.buff_amount * 100:.1f}%. Stacks with multiple casts."
    def on_hit_render_callback(self, source, board):
        # Return particle burst descriptor used by visualizer to spawn particles
        return {
            'type': 'particles',
            'num': 40,
            'base_color_hint': None,  # visualizer will map team -> color
            'lifetime_range': (0.7, 1.6),
            'size_range': (4, 7),
            'speed_mult_range': (0.8, 2.2),
        }
    
    def update_level(self, new_level: int):
        self.buff_amount = 0.25 + (new_level - 1) * 0.025  # Increase buff by 2.5% per level


# Simple factory to get spell instances by name for visualizer/event handling
_SPELL_CLASS_MAP = {
    'single_target_magic_damage_splash': FireballSpell,
    'adjacent_physical_damage': SpinSlashSpell,
    'self_heal': SelfHealSpell,
    'blink_lowest_health_physical_damage': AssassinBlinkSpell,
    'self_attack_speed_buff': AttackSpeedBuffSpell,
}

def get_spell_instance_by_name(name: str) -> Optional[AbstractSpell]:
    cls = _SPELL_CLASS_MAP.get(name)
    if cls is None:
        return None
    try:
        return cls()
    except Exception:
        return None
