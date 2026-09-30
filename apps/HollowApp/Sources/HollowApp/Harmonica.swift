//
//  Harmonica.swift
//  Hollow
//
//  A high-performance Swift port of Charmbracelet's Harmonica physics engine
//  (based on Ryan Juckett's damped simple harmonic oscillator algorithm).
//
//  Provides:
//  1. Damped harmonic spring physics (under-damped, critically damped, over-damped)
//  2. Projectile / particle physics with velocity, acceleration, and gravity vectors
//  3. SwiftUI animation utilities and spring-driven view modifiers
//

import SwiftUI

// MARK: - Harmonica Namespace

public enum Harmonica {
    /// Machine epsilon for floating-point calculations, matching `math.Nextafter(1, 2) - 1`.
    public static let epsilon: Double = Double.ulpOfOne

    /// Returns a time delta for a given number of frames per second.
    ///
    /// Example:
    /// ```swift
    /// let spring = Harmonica.Spring(deltaTime: Harmonica.fps(60), angularFrequency: 6.0, dampingRatio: 0.5)
    /// ```
    public static func fps(_ n: Int) -> Double {
        guard n > 0 else { return 1.0 / 60.0 }
        return 1.0 / Double(n)
    }
}

// MARK: - Point & Vector

extension Harmonica {
    /// A 3D coordinate point on a plane or in space.
    public struct Point: Sendable, Hashable, Equatable {
        public var x: Double
        public var y: Double
        public var z: Double

        public init(x: Double = 0, y: Double = 0, z: Double = 0) {
            self.x = x
            self.y = y
            self.z = z
        }

        public init(_ x: Double, _ y: Double, _ z: Double = 0) {
            self.x = x
            self.y = y
            self.z = z
        }

        public static let zero = Point(0, 0, 0)
    }

    /// A 3D vector carrying magnitude and direction.
    public struct Vector: Sendable, Hashable, Equatable {
        public var x: Double
        public var y: Double
        public var z: Double

        public init(x: Double = 0, y: Double = 0, z: Double = 0) {
            self.x = x
            self.y = y
            self.z = z
        }

        public init(_ x: Double, _ y: Double, _ z: Double = 0) {
            self.x = x
            self.y = y
            self.z = z
        }

        public static let zero = Vector(0, 0, 0)

        /// Standard Cartesian gravity (origin at bottom-left, y points upwards).
        public static let gravity = Vector(0, -9.81, 0)

        /// Terminal / screen gravity (origin at top-left, y points downwards).
        public static let terminalGravity = Vector(0, 9.81, 0)

        public var magnitude: Double {
            (x * x + y * y + z * z).squareRoot()
        }

        public static func + (lhs: Vector, rhs: Vector) -> Vector {
            Vector(lhs.x + rhs.x, lhs.y + rhs.y, lhs.z + rhs.z)
        }

        public static func * (lhs: Vector, scalar: Double) -> Vector {
            Vector(lhs.x * scalar, lhs.y * scalar, lhs.z * scalar)
        }
    }
}

// MARK: - Projectile Physics

extension Harmonica {
    /// A physics projectile simulation with position, velocity, and acceleration.
    ///
    /// Ported directly from Charmbracelet's `harmonica.Projectile`.
    public struct Projectile: Sendable, Equatable {
        public var pos: Point
        public var vel: Vector
        public var acc: Vector
        public var deltaTime: Double

        public init(
            deltaTime: Double = Harmonica.fps(60),
            initialPosition: Point = .zero,
            initialVelocity: Vector = .zero,
            initialAcceleration: Vector = .terminalGravity
        ) {
            self.deltaTime = deltaTime
            self.pos = initialPosition
            self.vel = initialVelocity
            self.acc = initialAcceleration
        }

        /// Updates position and velocity by one time delta and returns the new position.
        @discardableResult
        public mutating func update() -> Point {
            pos.x += vel.x * deltaTime
            pos.y += vel.y * deltaTime
            pos.z += vel.z * deltaTime

            vel.x += acc.x * deltaTime
            vel.y += acc.y * deltaTime
            vel.z += acc.z * deltaTime

            return pos
        }

        public var position: Point { pos }
        public var velocity: Vector { vel }
        public var acceleration: Vector { acc }
    }
}

// MARK: - Spring Physics (Damped Harmonic Oscillator)

extension Harmonica {
    /// Classification of spring motion based on damping ratio.
    public enum DampingType: String, Sendable, CaseIterable {
        /// Damping ratio < 1: reaches equilibrium quickly, overshoots and oscillates.
        case underDamped = "Under-damped"
        /// Damping ratio == 1: reaches equilibrium as fast as possible without oscillating.
        case criticallyDamped = "Critically damped"
        /// Damping ratio > 1: never oscillates, reaches equilibrium slower than critical.
        case overDamped = "Over-damped"
    }

    /// Precomputed spring coefficients and simulator.
    ///
    /// Implements Ryan Juckett's simple damped harmonic oscillator algorithm.
    public struct Spring: Sendable, Equatable {
        public let deltaTime: Double
        public let angularFrequency: Double
        public let dampingRatio: Double

        public let posPosCoef: Double
        public let posVelCoef: Double
        public let velPosCoef: Double
        public let velVelCoef: Double

        /// The damping category for this spring configuration.
        public var dampingType: DampingType {
            if dampingRatio > 1.0 + Harmonica.epsilon {
                return .overDamped
            } else if dampingRatio < 1.0 - Harmonica.epsilon {
                return .underDamped
            } else {
                return .criticallyDamped
            }
        }

        /// Initializes a new Spring, precomputing motion coefficients.
        ///
        /// - Parameters:
        ///   - deltaTime: The frame step in seconds (e.g. `Harmonica.fps(60)`).
        ///   - angularFrequency: Speed / frequency of motion (higher is faster).
        ///   - dampingRatio: Springiness (under-damped < 1.0, critical = 1.0, over-damped > 1.0).
        public init(
            deltaTime: Double,
            angularFrequency: Double,
            dampingRatio: Double
        ) {
            let clampedFreq = max(0.0, angularFrequency)
            let clampedDamp = max(0.0, dampingRatio)

            self.deltaTime = deltaTime
            self.angularFrequency = clampedFreq
            self.dampingRatio = clampedDamp

            // If there is no angular frequency, the spring will not move (identity).
            if clampedFreq < Harmonica.epsilon {
                self.posPosCoef = 1.0
                self.posVelCoef = 0.0
                self.velPosCoef = 0.0
                self.velVelCoef = 1.0
                return
            }

            if clampedDamp > 1.0 + Harmonica.epsilon {
                // Over-damped
                let za = -clampedFreq * clampedDamp
                let zb = clampedFreq * (clampedDamp * clampedDamp - 1.0).squareRoot()
                let z1 = za - zb
                let z2 = za + zb

                let e1 = exp(z1 * deltaTime)
                let e2 = exp(z2 * deltaTime)

                let invTwoZb = 1.0 / (2.0 * zb) // = 1 / (z2 - z1)

                let e1OverTwoZb = e1 * invTwoZb
                let e2OverTwoZb = e2 * invTwoZb

                let z1e1OverTwoZb = z1 * e1OverTwoZb
                let z2e2OverTwoZb = z2 * e2OverTwoZb

                self.posPosCoef = e1OverTwoZb * z2 - z2e2OverTwoZb + e2
                self.posVelCoef = -e1OverTwoZb + e2OverTwoZb
                self.velPosCoef = (z1e1OverTwoZb - z2e2OverTwoZb + e2) * z2
                self.velVelCoef = -z1e1OverTwoZb + z2e2OverTwoZb

            } else if clampedDamp < 1.0 - Harmonica.epsilon {
                // Under-damped
                let omegaZeta = clampedFreq * clampedDamp
                let alpha = clampedFreq * (1.0 - clampedDamp * clampedDamp).squareRoot()

                let expTerm = exp(-omegaZeta * deltaTime)
                let cosTerm = cos(alpha * deltaTime)
                let sinTerm = sin(alpha * deltaTime)

                let invAlpha = 1.0 / alpha

                let expSin = expTerm * sinTerm
                let expCos = expTerm * cosTerm
                let expOmegaZetaSinOverAlpha = expTerm * omegaZeta * sinTerm * invAlpha

                self.posPosCoef = expCos + expOmegaZetaSinOverAlpha
                self.posVelCoef = expSin * invAlpha
                self.velPosCoef = -expSin * alpha - omegaZeta * expOmegaZetaSinOverAlpha
                self.velVelCoef = expCos - expOmegaZetaSinOverAlpha

            } else {
                // Critically damped
                let expTerm = exp(-clampedFreq * deltaTime)
                let timeExp = deltaTime * expTerm
                let timeExpFreq = timeExp * clampedFreq

                self.posPosCoef = timeExpFreq + expTerm
                self.posVelCoef = timeExp
                self.velPosCoef = -clampedFreq * timeExpFreq
                self.velVelCoef = -timeExpFreq + expTerm
            }
        }

        /// Convenience initializer using frames-per-second.
        public init(fps: Int = 60, frequency: Double, damping: Double) {
            self.init(
                deltaTime: Harmonica.fps(fps),
                angularFrequency: frequency,
                dampingRatio: damping
            )
        }

        /// Updates position and velocity towards a given equilibrium target.
        ///
        /// - Parameters:
        ///   - pos: Current position.
        ///   - vel: Current velocity.
        ///   - equilibrium: The target destination value.
        /// - Returns: A tuple `(pos, vel)` containing the updated state.
        public func update(pos: Double, vel: Double, equilibrium: Double) -> (pos: Double, vel: Double) {
            let oldPos = pos - equilibrium // update in equilibrium relative space
            let oldVel = vel

            let newPos = oldPos * posPosCoef + oldVel * posVelCoef + equilibrium
            let newVel = oldPos * velPosCoef + oldVel * velVelCoef

            return (newPos, newVel)
        }

        // MARK: - Built-in Tuned Presets

        /// Snappy response with gentle settling, ideal for UI clicks and tab switches.
        public static let snappy = Spring(frequency: 8.0, damping: 0.65)

        /// Playful, visible bounce with light under-damping.
        public static let bouncy = Spring(frequency: 6.0, damping: 0.35)

        /// Smooth, calm motion with minimal oscillation.
        public static let smooth = Spring(frequency: 5.0, damping: 0.85)

        /// Soft, gentle easing.
        public static let gentle = Spring(frequency: 4.0, damping: 0.75)

        /// Critically damped: reaches target in minimum time with zero overshoot.
        public static let critical = Spring(frequency: 6.0, damping: 1.0)

        /// High oscillation spring for wobble effects.
        public static let wobbly = Spring(frequency: 7.0, damping: 0.18)
    }
}

// MARK: - Harmonica Interactive Spring State & Observable Driver

extension Harmonica {
    /// A lightweight observable model that drives a spring animation to a target value.
    @Observable
    @MainActor
    public final class SpringDriver {
        public var value: Double
        public var velocity: Double = 0
        public var target: Double {
            didSet {
                if target != oldValue {
                    startIfNeeded()
                }
            }
        }

        public var spring: Spring
        public private(set) var isRunning: Bool = false

        private var animationTask: Task<Void, Never>?

        public init(initialValue: Double = 0, spring: Spring = .snappy) {
            self.value = initialValue
            self.target = initialValue
            self.spring = spring
        }

        public func setTarget(_ newTarget: Double) {
            self.target = newTarget
        }

        public func impulse(_ velocityDelta: Double) {
            self.velocity += velocityDelta
            startIfNeeded()
        }

        public func reset(to newValue: Double) {
            animationTask?.cancel()
            animationTask = nil
            value = newValue
            target = newValue
            velocity = 0
            isRunning = false
        }

        private func startIfNeeded() {
            guard animationTask == nil else { return }
            isRunning = true

            let frameInterval = UInt64(spring.deltaTime * 1_000_000_000)

            animationTask = Task { @MainActor in
                while !Task.isCancelled {
                    let updated = spring.update(pos: value, vel: velocity, equilibrium: target)
                    value = updated.pos
                    velocity = updated.vel

                    // Equilibrium threshold check
                    if abs(value - target) < 0.001 && abs(velocity) < 0.005 {
                        value = target
                        velocity = 0
                        isRunning = false
                        animationTask = nil
                        break
                    }

                    try? await Task.sleep(nanoseconds: frameInterval)
                }
            }
        }
    }
}

extension Harmonica {
    /// Standard SwiftUI spring animation matching Harmonica snappy physics.
    public static func spring(response: Double = 0.35, dampingFraction: Double = 0.65) -> Animation {
        .spring(response: response, dampingFraction: dampingFraction)
    }
}

// MARK: - SwiftUI View Modifiers

extension View {
    /// Applies a spring scale effect on hover or press using Harmonica spring parameters.
    public func harmonicaInteractiveScale(
        isHovered: Bool,
        isPressed: Bool,
        hoverScale: CGFloat = 1.03,
        pressedScale: CGFloat = 0.96
    ) -> some View {
        let targetScale: CGFloat = isPressed ? pressedScale : (isHovered ? hoverScale : 1.0)
        return self
            .scaleEffect(targetScale)
            .animation(Harmonica.spring(), value: targetScale)
    }
}

