import HuraKit
import Observation
import StoreKit

/// hura cloud Pro, bought through the App Store: the product the service
/// offers, buying it for the account signed in, and handing every
/// transaction to the service, which asks Apple what it is and puts the
/// account on its plan. The plan is always the service's to say; nothing
/// here decides it.
@MainActor
@Observable
final class StoreModel {
    /// The subscription the service offers, as the App Store sells it here.
    private(set) var product: Product?
    private(set) var busy = false
    var error: String?

    @ObservationIgnored private let cloud: Cloud
    @ObservationIgnored private weak var account: AccountModel?
    @ObservationIgnored private var updates: Task<Void, Never>?

    init(cloud: Cloud = .shared) {
        self.cloud = cloud
    }

    /// Hands over what happens outside `buy`: a renewal, a purchase approved
    /// later (Ask to Buy), one from another of this Apple Account's devices,
    /// a refund. And what was left unfinished, the service unreachable when
    /// it was made. Once, at launch.
    func listen(account: AccountModel) {
        self.account = account
        guard updates == nil else { return }
        updates = Task { [weak self] in
            for await result in Transaction.updates {
                await self?.handOver(result)
            }
        }
        Task { await handOverUnfinished() }
    }

    /// Transactions not yet handed over: after signing in, or at launch.
    func handOverUnfinished() async {
        for await result in Transaction.unfinished {
            await handOver(result)
        }
    }

    /// The product `id`, from the App Store, once.
    func load(_ id: String?) async {
        guard let id, product?.id != id else { return }
        do {
            product = try await Product.products(for: [id]).first
        } catch {
            self.error = error.userMessage
        }
    }

    /// Buys the subscription for the account signed in, which the purchase
    /// names, so the service knows whose it is.
    func buy() async {
        guard let product, let id = account?.account?.account, let token = UUID(uuidString: id) else { return }
        await working {
            switch try await product.purchase(options: [.appAccountToken(token)]) {
            case let .success(result):
                await handOver(result)
            case .pending:
                error = "The purchase is waiting to be approved. Pro starts once it is."
            case .userCancelled:
                break
            @unknown default:
                break
            }
        }
    }

    /// Asks the App Store for this Apple Account's purchases and hands over
    /// every subscription it has now.
    func restore() async {
        await working {
            do {
                try await AppStore.sync()
            } catch StoreKitError.userCancelled {
                return
            }
            var found = false
            for await result in Transaction.currentEntitlements {
                found = true
                await handOver(result)
            }
            if !found { error = "This Apple Account has no hura cloud subscription to restore." }
        }
    }

    /// Hands a transaction to the service, then finishes it. Left unfinished
    /// while the service cannot be reached, or nobody is signed in, so it
    /// comes back to try again; finished once the service has said yes or no.
    private func handOver(_ result: VerificationResult<Transaction>) async {
        guard case let .verified(transaction) = result else { return }
        guard transaction.productType == .autoRenewable else {
            await transaction.finish()
            return
        }
        guard await cloud.isSignedIn else { return }
        do {
            try await cloud.claimAppStore(transactionID: transaction.id)
            await transaction.finish()
        } catch let refused as CloudError where (400..<500).contains(refused.status) && !refused.isSignedOut {
            // Another account's, or nothing Apple knows of: asking again
            // would only be told the same.
            error = refused.userMessage
            await transaction.finish()
        } catch {
            self.error = error.userMessage
        }
        await account?.load()
    }

    private func working(_ body: () async throws -> Void) async {
        busy = true
        error = nil
        defer { busy = false }
        do { try await body() } catch { self.error = error.userMessage }
    }
}

extension Product.SubscriptionPeriod {
    /// "month", "3 months", "year".
    var words: String {
        let unit = switch unit {
        case .day: "day"
        case .week: "week"
        case .month: "month"
        case .year: "year"
        @unknown default: "period"
        }
        return value == 1 ? unit : "\(value) \(unit)s"
    }
}
